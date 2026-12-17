//! 실제 장치(마이크, 시스템 오디오)에서 소리를 가져오는 어댑터.
//!
//! `cpal` 라이브러리를 쓴다. 마이크와 시스템 오디오는 "어떤 장치를 여느냐"만 다르다.
//! - 마이크: 기본 입력 장치를 연다.
//! - 시스템 오디오: 기본 **출력** 장치를 입력처럼 연다. 그러면 그 장치로 나가는 소리를
//!   그대로 받는다(루프백). Windows는 WASAPI, macOS 14.6 이상은 CoreAudio 탭이 이를 지원한다.
//!
//! `cpal`의 스트림은 만든 스레드를 떠날 수 없어서, 캡처마다 전용 스레드를 하나 띄우고
//! 그 스레드가 멈춤 신호를 받을 때까지 스트림을 쥐고 있게 한다.

use std::sync::mpsc;
use std::thread;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use desktrans_core::audio::{AudioChunk, AudioFormat, AudioOrigin};
use desktrans_core::ports::{AudioError, AudioSource, ChunkHandler, RunningCapture};

pub struct DeviceAudioSource {
    origin: AudioOrigin,
}

impl DeviceAudioSource {
    pub fn new(origin: AudioOrigin) -> Self {
        Self { origin }
    }
}

impl AudioSource for DeviceAudioSource {
    fn start(&self, on_chunk: ChunkHandler) -> Result<RunningCapture, AudioError> {
        let origin = self.origin;
        let (report_started, started) = mpsc::channel();
        // 이 송신자가 버려지면 캡처 스레드의 `recv`가 깨어나 스트림을 닫는다.
        let (stop_when_dropped, stop_signal) = mpsc::channel::<()>();

        thread::Builder::new()
            .name(format!("audio-capture-{origin:?}"))
            .spawn(move || match open_stream(origin, on_chunk) {
                Ok(stream) => {
                    let _ = report_started.send(Ok(()));
                    let _ = stop_signal.recv();
                    drop(stream);
                }
                Err(error) => {
                    let _ = report_started.send(Err(error));
                }
            })
            .map_err(|error| AudioError::CaptureFailed(error.to_string()))?;

        started
            .recv()
            .map_err(|_| AudioError::CaptureFailed("캡처 스레드가 응답하지 않습니다.".into()))??;
        Ok(RunningCapture::new(stop_when_dropped))
    }
}

fn open_stream(origin: AudioOrigin, on_chunk: ChunkHandler) -> Result<cpal::Stream, AudioError> {
    let host = cpal::default_host();
    let (device, config) = match origin {
        AudioOrigin::Microphone => {
            let device = host
                .default_input_device()
                .ok_or_else(|| AudioError::DeviceNotFound("마이크".into()))?;
            let config = device.default_input_config().map_err(capture_failed)?;
            (device, config)
        }
        AudioOrigin::SystemAudio => {
            let device = host
                .default_output_device()
                .ok_or_else(|| AudioError::DeviceNotFound("스피커".into()))?;
            reject_output_device_that_would_record_its_own_microphone(&device)?;
            let config = device.default_output_config().map_err(capture_failed)?;
            (device, config)
        }
    };

    let format = AudioFormat {
        sample_rate: config.sample_rate(),
        channels: config.channels(),
    };
    let sample_format = config.sample_format();
    let config = config.into();
    let stream = match sample_format {
        SampleFormat::F32 => build_stream::<f32>(&device, config, format, on_chunk),
        SampleFormat::I16 => build_stream::<i16>(&device, config, format, on_chunk),
        SampleFormat::U16 => build_stream::<u16>(&device, config, format, on_chunk),
        SampleFormat::I32 => build_stream::<i32>(&device, config, format, on_chunk),
        other => Err(AudioError::Unsupported(format!(
            "지원하지 않는 오디오 샘플 형식입니다: {other}"
        ))),
    }?;
    stream.play().map_err(capture_failed)?;
    Ok(stream)
}

/// macOS에서 `cpal`은 출력 장치가 입력도 지원하면(일부 USB 헤드셋) 루프백 대신 그 장치의
/// 마이크를 녹음한다. 조용히 엉뚱한 소리를 받아쓰는 것보다 알려주는 편이 낫다.
fn reject_output_device_that_would_record_its_own_microphone(
    device: &cpal::Device,
) -> Result<(), AudioError> {
    if cfg!(target_os = "macos") && device.supports_input() {
        return Err(AudioError::Unsupported(
            "현재 출력 장치는 마이크가 함께 달린 장치라 시스템 오디오를 캡처할 수 없습니다. \
             소리 출력을 다른 장치(내장 스피커 등)로 바꿔 주세요."
                .into(),
        ));
    }
    Ok(())
}

/// 장치가 주는 샘플(정수일 수도 있다)을 -1~1 범위의 `f32`로 바꿔 넘기는 스트림을 만든다.
fn build_stream<Sample>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    format: AudioFormat,
    mut on_chunk: ChunkHandler,
) -> Result<cpal::Stream, AudioError>
where
    Sample: SizedSample,
    f32: FromSample<Sample>,
{
    device
        .build_input_stream(
            config,
            move |samples: &[Sample], _: &cpal::InputCallbackInfo| {
                on_chunk(AudioChunk {
                    format,
                    samples: samples.iter().map(|&s| f32::from_sample_(s)).collect(),
                });
            },
            |error| eprintln!("오디오 스트림 오류: {error}"),
            None,
        )
        .map_err(capture_failed)
}

fn capture_failed(error: cpal::Error) -> AudioError {
    AudioError::CaptureFailed(error.to_string())
}

/// 실제 장치와 OS 권한이 필요한 테스트. 평소 `cargo test`에서는 건너뛰고,
/// 직접 확인할 때 `cargo test -p desktrans -- --ignored --nocapture`로 돌린다.
#[cfg(test)]
mod hardware_tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use desktrans_core::audio::level::level_of;

    use super::*;

    /// 2초 동안 캡처하고, 받은 조각들을 돌려준다.
    fn capture_for_two_seconds(origin: AudioOrigin) -> Vec<AudioChunk> {
        let (sender, receiver) = mpsc::channel();
        let capture = DeviceAudioSource::new(origin)
            .start(Box::new(move |chunk| {
                let _ = sender.send(chunk);
            }))
            .unwrap();
        thread::sleep(Duration::from_secs(2));
        drop(capture);
        receiver.iter().collect()
    }

    fn assert_about_two_seconds_of_audio(chunks: &[AudioChunk]) {
        let format = chunks.first().expect("조각을 하나도 받지 못했다").format;
        let frames: usize = chunks
            .iter()
            .map(|chunk| chunk.samples.len() / usize::from(format.channels))
            .sum();
        let seconds = frames as f64 / f64::from(format.sample_rate);
        let loudest = chunks
            .iter()
            .map(|chunk| level_of(&chunk.samples))
            .fold(0.0, f32::max);
        println!("형식: {format:?}, 길이: {seconds:.2}초, 가장 큰 레벨: {loudest:.2}");
        assert!((1.5..=2.5).contains(&seconds), "{seconds}초");
    }

    #[test]
    #[ignore = "스피커와 시스템 오디오 캡처 권한이 필요하다"]
    fn captures_system_audio() {
        assert_about_two_seconds_of_audio(&capture_for_two_seconds(AudioOrigin::SystemAudio));
    }

    #[test]
    #[ignore = "마이크와 마이크 권한이 필요하다"]
    fn captures_the_microphone() {
        assert_about_two_seconds_of_audio(&capture_for_two_seconds(AudioOrigin::Microphone));
    }
}
