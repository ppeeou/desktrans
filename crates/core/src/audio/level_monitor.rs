//! 입력 확인: 각 오디오 소스가 지금 소리를 얼마나 크게 받고 있는지 계속 알려준다.
//!
//! 사용자가 회의를 시작하기 전에 "시스템 오디오와 마이크가 제대로 잡히는지" 눈으로
//! 확인할 수 있게 하는 기능이다. 실제 파이프라인과 같은 변환(16kHz 모노)을 거치므로,
//! 여기서 레벨이 움직이면 음성 인식에도 소리가 들어간다고 볼 수 있다.

use std::sync::Arc;

use super::level::LevelMeter;
use super::mono16k::{ChunkConverter, TARGET_SAMPLE_RATE};
use super::{AudioChunk, AudioOrigin};
use crate::ports::{AudioError, AudioSource, ChunkHandler, RunningCapture};

/// 레벨을 1초에 몇 번 알릴지.
const READINGS_PER_SECOND: u32 = 10;

/// 진행 중인 입력 확인. 이 값을 버리면 모든 캡처가 멈춘다.
pub struct LevelMonitor {
    _captures: Vec<RunningCapture>,
}

impl LevelMonitor {
    /// 주어진 소스들의 캡처를 시작한다. 레벨이 나올 때마다 `on_level(어느 소스, 0~1)`이 불린다.
    ///
    /// 소스 하나라도 시작하지 못하면, 이미 시작한 캡처를 모두 멈추고 오류를 돌려준다.
    pub fn start(
        sources: Vec<(AudioOrigin, Box<dyn AudioSource>)>,
        on_level: impl Fn(AudioOrigin, f32) + Send + Sync + 'static,
    ) -> Result<Self, AudioError> {
        let on_level = Arc::new(on_level);
        let mut captures = Vec::new();
        for (origin, source) in sources {
            let on_level = Arc::clone(&on_level);
            let handler = level_reporting_handler(move |level| on_level(origin, level));
            captures.push(source.start(handler)?);
        }
        Ok(Self {
            _captures: captures,
        })
    }
}

/// 소리 조각을 받아 16kHz 모노로 바꾸고, 일정 간격으로 레벨을 알리는 핸들러를 만든다.
fn level_reporting_handler(report: impl Fn(f32) + Send + 'static) -> ChunkHandler {
    let mut converter = ChunkConverter::default();
    let mut meter = LevelMeter::new((TARGET_SAMPLE_RATE / READINGS_PER_SECOND) as usize);

    Box::new(move |chunk: AudioChunk| {
        for level in meter.push(&converter.push(&chunk)) {
            report(level);
        }
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::audio::AudioFormat;
    use crate::testing::FakeAudioSource;

    const MONO_16K: AudioFormat = AudioFormat {
        sample_rate: 16_000,
        channels: 1,
    };

    fn chunk_of(value: f32, seconds: f32) -> AudioChunk {
        AudioChunk {
            format: MONO_16K,
            samples: vec![value; (16_000.0 * seconds) as usize],
        }
    }

    /// 모니터를 돌리고, 알려온 레벨을 순서대로 모아 돌려준다.
    fn collect_levels(
        sources: Vec<(AudioOrigin, Box<dyn AudioSource>)>,
    ) -> Result<Vec<(AudioOrigin, f32)>, AudioError> {
        let collected = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&collected);
        let _monitor = LevelMonitor::start(sources, move |origin, level| {
            sink.lock().unwrap().push((origin, level));
        })?;
        let levels = collected.lock().unwrap().clone();
        Ok(levels)
    }

    #[test]
    fn reports_ten_levels_per_second_of_audio() {
        let source = FakeAudioSource::playing(vec![chunk_of(1.0, 0.5)]);

        let levels = collect_levels(vec![(AudioOrigin::Microphone, Box::new(source))]).unwrap();

        assert_eq!(levels, vec![(AudioOrigin::Microphone, 1.0); 5]);
    }

    #[test]
    fn each_source_is_reported_under_its_own_origin() {
        let loud_system = FakeAudioSource::playing(vec![chunk_of(1.0, 0.1)]);
        let silent_microphone = FakeAudioSource::playing(vec![chunk_of(0.0, 0.1)]);

        let levels = collect_levels(vec![
            (AudioOrigin::SystemAudio, Box::new(loud_system)),
            (AudioOrigin::Microphone, Box::new(silent_microphone)),
        ])
        .unwrap();

        assert_eq!(
            levels,
            [
                (AudioOrigin::SystemAudio, 1.0),
                (AudioOrigin::Microphone, 0.0)
            ]
        );
    }

    #[test]
    fn a_source_that_cannot_start_fails_the_whole_monitor() {
        let working = FakeAudioSource::playing(vec![chunk_of(1.0, 0.1)]);
        let broken = FakeAudioSource::failing(AudioError::DeviceNotFound("마이크".into()));

        let result = collect_levels(vec![
            (AudioOrigin::SystemAudio, Box::new(working)),
            (AudioOrigin::Microphone, Box::new(broken)),
        ]);

        assert_eq!(result, Err(AudioError::DeviceNotFound("마이크".into())));
    }

    #[test]
    fn a_format_change_mid_stream_is_handled() {
        let stereo_48k = AudioFormat {
            sample_rate: 48_000,
            channels: 2,
        };
        let source = FakeAudioSource::playing(vec![
            chunk_of(1.0, 0.1),
            AudioChunk {
                format: stereo_48k,
                samples: vec![1.0; 2 * 48_000],
            },
        ]);

        let levels = collect_levels(vec![(AudioOrigin::SystemAudio, Box::new(source))]).unwrap();

        // 16kHz 0.1초 → 1개, 48kHz 1초 → 끝부분 보류를 빼고 9개 이상.
        assert!(levels.len() >= 10, "{}", levels.len());
        assert!(levels.iter().skip(2).all(|(_, level)| *level > 0.99));
    }
}
