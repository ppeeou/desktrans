//! 포트: 순수 로직이 외부 세계에 기대하는 것을 trait으로 적어 둔 곳.
//!
//! 실제 구현(어댑터)은 `src-tauri/src/adapters`에, 테스트용 가짜 구현은 `testing`에 있다.
//! 로직은 포트만 알기 때문에, 진짜 마이크나 모델 없이도 가짜를 꽂아 테스트할 수 있다.

use thiserror::Error;

use crate::audio::AudioChunk;

/// 소리 조각이 준비될 때마다 호출되는 함수. 캡처 스레드에서 불린다.
pub type ChunkHandler = Box<dyn FnMut(AudioChunk) + Send + 'static>;

/// 소리가 나오는 곳. 마이크, 시스템 오디오, WAV 파일 등.
pub trait AudioSource {
    /// 캡처를 시작한다. 돌려받은 `RunningCapture`를 쥐고 있는 동안 `on_chunk`가 계속 호출된다.
    fn start(&self, on_chunk: ChunkHandler) -> Result<RunningCapture, AudioError>;
}

/// 진행 중인 캡처. 이 값을 버리면(drop) 캡처가 멈춘다.
pub struct RunningCapture {
    _stops_capture_when_dropped: Box<dyn Send>,
}

impl RunningCapture {
    /// `stops_capture_when_dropped`가 버려질 때 캡처가 멈추도록 어댑터가 만들어 넘긴다.
    pub fn new(stops_capture_when_dropped: impl Send + 'static) -> Self {
        Self {
            _stops_capture_when_dropped: Box::new(stops_capture_when_dropped),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Error)]
pub enum AudioError {
    #[error("{0} 장치를 찾을 수 없습니다.")]
    DeviceNotFound(String),
    #[error("{0}")]
    Unsupported(String),
    #[error("오디오를 캡처할 수 없습니다: {0}")]
    CaptureFailed(String),
}

/// 짧은 소리 토막(프레임) 하나가 말소리인지 판단한다.
///
/// 프레임은 16kHz 모노이고 길이는 `segmenter::FRAME_SAMPLES`로 일정하다.
/// 앞선 프레임들을 기억해 판단에 쓸 수 있도록 `&mut self`를 받는다.
pub trait SpeechDetector: Send {
    fn is_speech(&mut self, frame: &[f32]) -> bool;
}

/// 발화 하나(16kHz 모노)를 글로 받아쓴다. 실제 구현은 Whisper.
pub trait Transcriber: Send {
    fn transcribe(&mut self, samples: &[f32]) -> Result<Transcription, TranscribeError>;
}

/// 받아쓰기 결과.
#[derive(Debug, Clone, PartialEq)]
pub struct Transcription {
    pub text: String,
    pub language: Language,
}

/// 발화에 쓰인 언어.
///
/// 이 앱이 다루는 언어는 영어와 한국어 둘뿐이다. 받아쓰기는 반드시 이 둘 중 하나로 한다.
/// 음성 인식 모델이 백 가지 언어를 알더라도 그중에서 고르게 두지 않는다. 그렇게 두면
/// 숨소리나 잡음을 엉뚱한 언어의 글자로 받아쓰는 일이 생긴다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    English,
    Korean,
}

impl Language {
    /// ISO 639-1 코드("en", "ko").
    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Korean => "ko",
        }
    }

    /// 소리가 영어일 가능성과 한국어일 가능성을 받아, 더 그럴듯한 쪽을 고른다.
    /// 둘이 같으면(둘 다 0인 경우 포함) 번역 대상인 영어로 본다.
    pub fn more_likely(english_probability: f32, korean_probability: f32) -> Self {
        if korean_probability > english_probability {
            Self::Korean
        } else {
            Self::English
        }
    }
}

#[derive(Debug, Clone, PartialEq, Error)]
#[error("음성을 받아쓸 수 없습니다: {0}")]
pub struct TranscribeError(pub String);

/// 글을 받아 글을 내놓는 언어 모델. 번역과 요약에 쓴다. 실제 구현은 Claude와 Ollama.
pub trait Llm: Send {
    /// 응답이 만들어지는 대로 조각을 `on_text`로 넘기고, 끝나면 전체 응답을 돌려준다.
    fn complete(
        &self,
        request: &LlmRequest,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<String, LlmError>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct LlmRequest {
    /// 모델이 맡을 역할과 따라야 할 지침.
    pub instructions: String,
    /// 이번에 처리할 내용.
    pub input: String,
    pub effort: Effort,
}

/// 모델이 답하기 전에 얼마나 깊이 생각할지.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effort {
    /// 빠른 응답이 중요할 때. 실시간 자막 번역.
    Quick,
    /// 품질이 중요할 때. 회의 요약.
    Thorough,
}

#[derive(Debug, Clone, PartialEq, Error)]
pub enum LlmError {
    #[error("Claude API 키가 없습니다. 설정에서 입력해 주세요.")]
    MissingApiKey,
    #[error("모델이 이 요청에 응답하기를 거절했습니다.")]
    Refused,
    #[error("언어 모델 요청에 실패했습니다: {0}")]
    Failed(String),
}

/// 지금이 몇 시인지 알려준다. 테스트에서는 고정된 시각을 돌려주는 가짜를 쓴다.
pub trait Clock: Send + Sync {
    /// 사용자의 지역 시간 기준 현재 시각.
    fn now(&self) -> chrono::NaiveDateTime;
}

/// 회의 폴더와 그 안의 파일을 저장하는 곳. 실제 구현은 디스크의 출력 폴더.
///
/// 폴더와 파일은 이름만으로 가리킨다. 그것이 디스크의 어디인지는 구현이 안다.
pub trait MeetingStore: Send + Sync {
    fn folder_exists(&self, folder: &str) -> bool;
    fn create_folder(&self, folder: &str) -> Result<(), StoreError>;
    /// 파일을 통째로 쓴다. 이미 있으면 덮어쓴다.
    fn write_file(&self, folder: &str, file: &str, contents: &str) -> Result<(), StoreError>;
    fn rename_folder(&self, from: &str, to: &str) -> Result<(), StoreError>;
    /// 폴더를 안의 파일과 함께 지운다.
    fn remove_folder(&self, folder: &str) -> Result<(), StoreError>;
}

#[derive(Debug, Clone, PartialEq, Error)]
#[error("회의 기록을 저장할 수 없습니다: {0}")]
pub struct StoreError(pub String);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_with_the_higher_probability_is_chosen() {
        assert_eq!(Language::more_likely(0.7, 0.2), Language::English);
        assert_eq!(Language::more_likely(0.1, 0.6), Language::Korean);
    }

    #[test]
    fn a_sound_that_is_neither_is_still_treated_as_one_of_the_two() {
        // 숨소리처럼 다른 언어(또는 아무 언어도 아닌 것)로 판단된 소리.
        assert_eq!(Language::more_likely(0.01, 0.03), Language::Korean);
        assert_eq!(Language::more_likely(0.0, 0.0), Language::English);
    }
}
