//! desktrans의 순수 로직.
//!
//! 마이크, Whisper, 네트워크, 파일, Tauri 같은 "외부 세계"에 닿는 코드는 여기에 두지 않는다.
//! 덕분에 이 크레이트의 테스트는 하드웨어·모델·인터넷 없이 어느 OS에서든 몇 초 안에 돈다.
//! 외부 세계와의 연결은 `src-tauri`의 어댑터가 맡는다.

pub mod audio;
pub mod clause_boundary;
pub mod clause_committer;
pub mod echo_filter;
pub mod folder_name;
pub mod interpreter;
pub mod lag_monitor;
pub mod llm;
pub mod meeting;
pub mod pipeline;
pub mod ports;
pub mod segmenter;
pub mod sentence_merger;
pub mod settings;
pub mod speech_detector;
pub mod summarize;
pub mod testing;
pub mod transcript_md;
pub mod translate;
pub mod web_address;
pub mod whisper_files;
