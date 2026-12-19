//! 오디오를 다루는 순수 로직과, 그 로직이 쓰는 기본 타입.
//!
//! 실제 장치에서 소리를 가져오는 일은 `ports::AudioSource`를 구현한 어댑터가 한다.
//! 여기 코드는 "숫자 배열로 된 소리"만 다룬다.

pub mod level;
pub mod level_monitor;
pub mod mono16k;

use serde::{Deserialize, Serialize};

/// 소리가 어디서 왔는지. 회의록에서 "상대"와 "나"를 구분하는 기준이 된다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AudioOrigin {
    /// PC에서 나오는 소리(회의 상대방, 영상).
    SystemAudio,
    /// 마이크로 들어오는 내 목소리.
    Microphone,
}

/// 오디오 샘플이 어떤 형식으로 담겨 있는지.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioFormat {
    /// 1초당 프레임 수(Hz).
    pub sample_rate: u32,
    /// 채널 수. 1이면 모노, 2면 스테레오.
    pub channels: u16,
}

/// 장치가 한 번에 넘겨주는 소리 조각. 형식은 장치마다 다르다.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioChunk {
    pub format: AudioFormat,
    /// -1.0 ~ 1.0 범위의 샘플. 채널이 여러 개면 프레임마다 채널 순서대로 번갈아 들어 있다
    /// (스테레오라면 왼쪽, 오른쪽, 왼쪽, 오른쪽, ...).
    pub samples: Vec<f32>,
}

impl AudioChunk {
    /// 이 조각에 담긴 소리의 길이.
    pub fn duration(&self) -> std::time::Duration {
        let samples_per_second =
            f64::from(self.format.sample_rate) * f64::from(self.format.channels);
        if samples_per_second == 0.0 {
            return std::time::Duration::ZERO;
        }
        std::time::Duration::from_secs_f64(self.samples.len() as f64 / samples_per_second)
    }
}
