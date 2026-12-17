//! WAV 파일을 오디오 소스로 쓰는 어댑터.
//!
//! 마이크나 스피커 없이도 "녹음된 회의"를 흘려 넣어 전체 파이프라인을 돌려볼 수 있게 한다.
//! 실제 장치처럼 0.1초 분량씩 끊어서 넘기며, `in_real_time`을 켜면 실제 시간에 맞춰
//! 천천히 넘긴다(자막이 뜨는 타이밍까지 재현할 때). 끄면 최대한 빨리 넘긴다(테스트용).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use desktrans_core::audio::{AudioChunk, AudioFormat};
use desktrans_core::ports::{AudioError, AudioSource, ChunkHandler, RunningCapture};
use hound::{SampleFormat, WavReader};

const CHUNK_DURATION: Duration = Duration::from_millis(100);

pub struct WavFileSource {
    path: PathBuf,
    in_real_time: bool,
}

impl WavFileSource {
    /// 파일을 최대한 빨리 읽어 넘기는 소스.
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            in_real_time: false,
        }
    }

    /// 실제 장치처럼 재생 속도에 맞춰 넘기게 한다.
    pub fn in_real_time(mut self) -> Self {
        self.in_real_time = true;
        self
    }
}

impl AudioSource for WavFileSource {
    fn start(&self, mut on_chunk: ChunkHandler) -> Result<RunningCapture, AudioError> {
        let (format, samples) = read_wav(&self.path)?;
        let frames_per_chunk =
            (f64::from(format.sample_rate) * CHUNK_DURATION.as_secs_f64()) as usize;
        let samples_per_chunk = (frames_per_chunk * usize::from(format.channels)).max(1);
        let in_real_time = self.in_real_time;

        let stopped = Arc::new(AtomicBool::new(false));
        let stop_when_dropped = StopFlag(Arc::clone(&stopped));
        thread::Builder::new()
            .name("audio-wav-playback".into())
            .spawn(move || {
                for chunk in samples.chunks(samples_per_chunk) {
                    if stopped.load(Ordering::Relaxed) {
                        break;
                    }
                    on_chunk(AudioChunk {
                        format,
                        samples: chunk.to_vec(),
                    });
                    if in_real_time {
                        thread::sleep(CHUNK_DURATION);
                    }
                }
            })
            .map_err(|error| AudioError::CaptureFailed(error.to_string()))?;

        Ok(RunningCapture::new(stop_when_dropped))
    }
}

/// 버려질 때 재생 스레드에 멈추라고 알린다.
struct StopFlag(Arc<AtomicBool>);

impl Drop for StopFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// WAV 파일 전체를 읽어 -1~1 범위의 `f32` 샘플로 바꾼다.
fn read_wav(path: &PathBuf) -> Result<(AudioFormat, Vec<f32>), AudioError> {
    let unreadable = |error: hound::Error| {
        AudioError::CaptureFailed(format!("WAV 파일 {}: {error}", path.display()))
    };
    let reader = WavReader::open(path).map_err(unreadable)?;
    let spec = reader.spec();
    let format = AudioFormat {
        sample_rate: spec.sample_rate,
        channels: spec.channels,
    };
    let samples = match spec.sample_format {
        SampleFormat::Float => reader.into_samples::<f32>().collect::<Result<Vec<_>, _>>(),
        SampleFormat::Int => {
            // 16비트라면 -32768~32767 범위의 정수다. 가장 큰 값으로 나눠 -1~1로 맞춘다.
            let full_scale = (1_i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .into_samples::<i32>()
                .map(|sample| sample.map(|value| value as f32 / full_scale))
                .collect()
        }
    }
    .map_err(unreadable)?;
    Ok((format, samples))
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use hound::{WavSpec, WavWriter};

    fn write_16_bit_wav(path: &PathBuf, sample_rate: u32, channels: u16, samples: &[i16]) {
        let spec = WavSpec {
            channels,
            sample_rate,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        };
        let mut writer = WavWriter::create(path, spec).unwrap();
        for &sample in samples {
            writer.write_sample(sample).unwrap();
        }
        writer.finalize().unwrap();
    }

    /// 소스를 끝까지 재생하고 받은 조각을 모두 돌려준다.
    fn play_to_end(source: &WavFileSource) -> Vec<AudioChunk> {
        let (sender, receiver) = mpsc::channel();
        let _capture = source
            .start(Box::new(move |chunk| sender.send(chunk).unwrap()))
            .unwrap();
        // 재생 스레드가 끝나면 송신자가 버려져 반복이 끝난다.
        receiver.iter().collect()
    }

    #[test]
    fn plays_the_whole_file_in_tenth_of_a_second_chunks() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("meeting.wav");
        // 8kHz 스테레오 0.25초 = 2000프레임 = 4000샘플.
        write_16_bit_wav(&path, 8_000, 2, &vec![16_384; 4_000]);

        let chunks = play_to_end(&WavFileSource::new(path));

        let chunk_sizes: Vec<usize> = chunks.iter().map(|chunk| chunk.samples.len()).collect();
        assert_eq!(chunk_sizes, [1_600, 1_600, 800]);
        for chunk in &chunks {
            assert_eq!(
                chunk.format,
                AudioFormat {
                    sample_rate: 8_000,
                    channels: 2
                }
            );
            assert!(chunk.samples.iter().all(|&sample| sample == 0.5));
        }
    }

    #[test]
    fn integer_samples_are_scaled_to_the_minus_one_to_one_range() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("extremes.wav");
        write_16_bit_wav(&path, 16_000, 1, &[i16::MIN, 0, i16::MAX]);

        let chunks = play_to_end(&WavFileSource::new(path));

        let samples = &chunks[0].samples;
        assert_eq!(samples[0], -1.0);
        assert_eq!(samples[1], 0.0);
        assert!((samples[2] - 1.0).abs() < 0.001);
    }

    #[test]
    fn a_missing_file_is_reported_with_its_path() {
        let source = WavFileSource::new(PathBuf::from("/no/such/meeting.wav"));

        let error = source.start(Box::new(|_| {})).err().unwrap();

        assert!(error.to_string().contains("/no/such/meeting.wav"));
    }

    #[test]
    fn dropping_the_capture_stops_real_time_playback_early() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("long.wav");
        // 10초 분량. 끝까지 재생하면 테스트가 10초 걸린다.
        write_16_bit_wav(&path, 8_000, 1, &vec![0; 80_000]);
        let (sender, receiver) = mpsc::channel();

        let capture = WavFileSource::new(path)
            .in_real_time()
            .start(Box::new(move |chunk| {
                let _ = sender.send(chunk);
            }))
            .unwrap();
        receiver.recv().unwrap();
        drop(capture);

        // 멈춘 뒤에는 조각이 더 오지 않고 곧 스레드가 끝난다(끝나지 않으면 여기서 멈춰 있게 된다).
        let chunks_after_stop = receiver.iter().count();
        assert!(chunks_after_stop <= 1, "{chunks_after_stop}");
    }
}
