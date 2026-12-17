use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use crate::ports::{Language, TranscribeError, Transcriber, Transcription};

/// 미리 정해 둔 결과를 차례로 내놓는 가짜 받아쓰기.
///
/// 정해 둔 결과를 다 쓰고도 더 부르면 패닉한다. 테스트가 예상보다 많은 발화를 만들었다는 뜻이다.
pub struct FakeTranscriber {
    results: VecDeque<Result<Transcription, TranscribeError>>,
    heard: Arc<Mutex<Vec<usize>>>,
}

impl FakeTranscriber {
    /// 부를 때마다 `texts`를 차례로, 영어 발화로 돌려준다.
    pub fn saying(texts: &[&str]) -> Self {
        Self::returning(
            texts
                .iter()
                .map(|text| {
                    Ok(Transcription {
                        text: text.to_string(),
                        language: Language::English,
                    })
                })
                .collect(),
        )
    }

    /// 부를 때마다 `results`를 차례로 돌려준다. 실패나 다른 언어를 섞을 때 쓴다.
    pub fn returning(results: Vec<Result<Transcription, TranscribeError>>) -> Self {
        Self {
            results: results.into(),
            heard: Arc::default(),
        }
    }

    /// 받아쓰기를 요청받은 발화들의 길이(샘플 수) 기록.
    /// 가짜를 파이프라인에 넘긴 뒤에도 볼 수 있도록 미리 받아 둔다.
    pub fn heard_lengths(&self) -> Arc<Mutex<Vec<usize>>> {
        Arc::clone(&self.heard)
    }
}

impl Transcriber for FakeTranscriber {
    fn transcribe(&mut self, samples: &[f32]) -> Result<Transcription, TranscribeError> {
        self.heard
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(samples.len());
        self.results
            .pop_front()
            .expect("FakeTranscriber에 정해 둔 결과보다 많은 발화가 들어왔다")
    }
}
