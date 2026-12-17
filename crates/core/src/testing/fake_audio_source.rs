use crate::audio::AudioChunk;
use crate::ports::{AudioError, AudioSource, ChunkHandler, RunningCapture};

/// 미리 정해 둔 소리 조각을 내놓는 가짜 오디오 소스.
///
/// `start`를 부르는 즉시, 같은 스레드에서 모든 조각을 순서대로 전달하고 끝난다.
/// 그래서 테스트는 기다림 없이 `start` 직후에 결과를 확인할 수 있다.
pub struct FakeAudioSource {
    outcome: Result<Vec<AudioChunk>, AudioError>,
}

impl FakeAudioSource {
    /// 시작하면 `chunks`를 차례로 내놓는다.
    pub fn playing(chunks: Vec<AudioChunk>) -> Self {
        Self {
            outcome: Ok(chunks),
        }
    }

    /// 시작하려 하면 `error`로 실패한다. 장치가 없거나 권한이 없는 상황을 흉내 낸다.
    pub fn failing(error: AudioError) -> Self {
        Self {
            outcome: Err(error),
        }
    }
}

impl AudioSource for FakeAudioSource {
    fn start(&self, mut on_chunk: ChunkHandler) -> Result<RunningCapture, AudioError> {
        for chunk in self.outcome.clone()? {
            on_chunk(chunk);
        }
        Ok(RunningCapture::new(()))
    }
}
