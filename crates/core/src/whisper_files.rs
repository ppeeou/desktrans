//! Whisper 모델 파일에 관한 규칙: 어디서 받는지, 받은 파일이 모델이 맞는지.
//!
//! 실제로 내려받고 디스크에 두는 일은 `src-tauri`의 어댑터가 한다.

use crate::settings::WhisperModel;

/// whisper.cpp가 변환해 둔 모델을 배포하는 곳.
pub const DEFAULT_DOWNLOAD_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main";

/// whisper.cpp 모델 파일은 모두 이 4바이트로 시작한다.
const MODEL_FILE_START: [u8; 4] = *b"lmgg";

/// 모델 파일을 내려받을 주소. `base_url`이 비어 있으면 기본 배포처에서 받는다.
///
/// `base_url`은 사내 미러처럼 같은 이름의 파일을 두는 다른 곳을 가리킬 때 쓴다.
pub fn download_url(base_url: &str, model: WhisperModel) -> String {
    let base = base_url.trim().trim_end_matches('/');
    let base = if base.is_empty() {
        DEFAULT_DOWNLOAD_URL
    } else {
        base
    };
    format!("{base}/{}", model.file_name())
}

/// 파일의 앞부분을 보고 Whisper 모델 파일인지 판단한다.
///
/// 사내망에서는 차단 안내 페이지가 모델 대신 내려오기도 한다. 그런 파일을 모델로
/// 저장해 두면 나중에 알 수 없는 오류로 드러나므로, 저장하기 전에 가려낸다.
pub fn is_model_file(first_bytes: &[u8]) -> bool {
    first_bytes.starts_with(&MODEL_FILE_START)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_come_from_the_default_host_unless_another_is_given() {
        assert_eq!(
            download_url("", WhisperModel::Base),
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin"
        );
        assert_eq!(
            download_url("   ", WhisperModel::Base),
            download_url("", WhisperModel::Base)
        );
    }

    #[test]
    fn another_host_serves_the_file_under_the_same_name() {
        assert_eq!(
            download_url("https://mirror.example.com/whisper/", WhisperModel::Small),
            "https://mirror.example.com/whisper/ggml-small.bin"
        );
    }

    #[test]
    fn a_model_file_is_recognized_by_how_it_starts() {
        assert!(is_model_file(b"lmgg\x99\xca\x00\x00"));
        assert!(!is_model_file(b"<!DOCTYPE html>"));
        assert!(!is_model_file(b"lm"));
        assert!(!is_model_file(b""));
    }
}
