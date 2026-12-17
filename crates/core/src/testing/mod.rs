//! 테스트에서 포트 자리에 꽂아 쓰는 가짜 구현.
//!
//! 진짜 장치나 모델 대신, 미리 정해 둔 값을 그대로 내놓는다.
//! `src-tauri`의 테스트에서도 쓸 수 있도록 일반 모듈로 공개해 둔다.

mod fake_audio_source;
mod fake_llm;
mod fake_transcriber;
mod fixed_clock;
mod loud_is_speech;
mod memory_store;

pub use fake_audio_source::FakeAudioSource;
pub use fake_llm::FakeLlm;
pub use fake_transcriber::FakeTranscriber;
pub use fixed_clock::FixedClock;
pub use loud_is_speech::LoudIsSpeech;
pub use memory_store::MemoryStore;
