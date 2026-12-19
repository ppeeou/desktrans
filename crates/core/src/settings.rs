//! 사용자 설정의 모양, 기본값, 유효성 규칙.
//!
//! 저장·불러오기는 `src-tauri`의 어댑터가 맡고, 여기서는 "설정이 어떻게 생겼고
//! 어떤 값이 허용되는가"만 정의한다.
//!
//! 모든 필드에 기본값이 있어서, 앱 업데이트로 필드가 추가되어도 예전 설정 파일을
//! 그대로 읽을 수 있다.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::web_address::{self, AddressProblem, Encryption};

/// 자막 글자 크기의 허용 범위(px).
pub const FONT_SIZE_RANGE_PX: std::ops::RangeInclusive<u32> = 12..=72;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub audio: AudioSettings,
    pub whisper_model: WhisperModel,
    /// 음성 인식 모델을 내려받을 곳. 비어 있으면 기본 배포처(Hugging Face)에서 받는다.
    /// 거기에 접속할 수 없는 사내망에서 미러를 가리키는 데 쓴다.
    pub whisper_download_url: String,
    /// 영어 발화를 한국어로 옮길 모델. 자막에 바로 쓰이므로 빠를수록 좋다.
    pub translation: LlmChoice,
    /// 회의가 끝난 뒤 요약을 쓸 모델. 한 번만 쓰이므로 느려도 품질이 좋은 편이 낫다.
    pub summary: LlmChoice,
    /// Claude API 주소. 비어 있으면 Anthropic에 직접 연결한다.
    /// 사내 게이트웨이를 거쳐야 하는 환경에서 그 주소를 넣는다.
    pub claude_base_url: String,
    /// Ollama 서버 주소. 번역이나 요약에 Ollama를 고른 경우에만 쓴다.
    pub ollama_url: String,
    /// 회의 폴더가 만들어질 위치. `None`이면 `문서/desktrans`를 쓴다.
    pub output_dir: Option<PathBuf>,
    pub overlay: OverlaySettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            audio: AudioSettings::default(),
            whisper_model: WhisperModel::default(),
            whisper_download_url: String::new(),
            translation: LlmChoice::default(),
            summary: LlmChoice::default(),
            claude_base_url: String::new(),
            ollama_url: crate::llm::ollama::DEFAULT_URL.to_string(),
            output_dir: None,
            overlay: OverlaySettings::default(),
        }
    }
}

/// 어느 서비스의 어떤 모델을 쓸지.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LlmChoice {
    pub provider: LlmProvider,
    /// 서비스가 쓰는 모델 이름. 예: `claude-opus-5-5`, `qwen3:8b`.
    pub model: String,
}

impl Default for LlmChoice {
    fn default() -> Self {
        Self {
            provider: LlmProvider::Claude,
            model: crate::llm::claude::MODELS[0].to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LlmProvider {
    /// Anthropic의 Claude. 인터넷과 API 키가 필요하다.
    Claude,
    /// 이 PC에서 도는 Ollama. 인터넷 없이 무료로 쓴다.
    Ollama,
}

/// 어떤 소리를 받아쓸지.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AudioSettings {
    /// PC에서 나오는 소리(회의 상대방, 영상).
    pub capture_system_audio: bool,
    /// 마이크로 들어오는 내 목소리.
    pub capture_microphone: bool,
    /// 스피커 소리를 마이크가 다시 잡은 것으로 보이는 발화를 버릴지.
    /// 켜 두면 같은 말이 두 번 기록되지 않지만, 상대방과 겹쳐 말한 내 말도 빠질 수 있다.
    pub skip_microphone_echo: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            capture_system_audio: true,
            capture_microphone: true,
            skip_microphone_echo: true,
        }
    }
}

/// 음성 인식 모델. 클수록 정확하지만 느리고 용량이 크다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WhisperModel {
    Base,
    Small,
    LargeV3Turbo,
}

impl WhisperModel {
    /// 고를 수 있는 모든 모델. 가벼운 것부터.
    pub const ALL: [Self; 3] = [Self::Base, Self::Small, Self::LargeV3Turbo];

    /// 모델 파일의 이름. whisper.cpp가 배포하는 파일 이름과 같다.
    pub fn file_name(self) -> &'static str {
        match self {
            Self::Base => "ggml-base.bin",
            Self::Small => "ggml-small.bin",
            // q5_0은 용량을 1/3로 줄인 버전이다. 정확도 차이는 거의 없다.
            Self::LargeV3Turbo => "ggml-large-v3-turbo-q5_0.bin",
        }
    }

    /// 내려받을 파일의 크기(바이트). 받기 전에 용량을 알려주는 데 쓴다.
    pub fn download_bytes(self) -> u64 {
        match self {
            Self::Base => 147_951_465,
            Self::Small => 487_601_967,
            Self::LargeV3Turbo => 574_041_195,
        }
    }
}

impl Default for WhisperModel {
    /// Apple Silicon은 GPU 가속이 되므로 큰 모델을, 그 외에는 CPU로도 실시간이 되는 모델을 고른다.
    fn default() -> Self {
        if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            Self::LargeV3Turbo
        } else {
            Self::Small
        }
    }
}

/// 자막 오버레이의 모양.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct OverlaySettings {
    pub font_size_px: u32,
    /// 자막 배경의 불투명도. 0.0(투명) ~ 1.0(불투명).
    pub background_opacity: f32,
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self {
            font_size_px: 24,
            background_opacity: 0.6,
        }
    }
}

#[derive(Debug, Error, PartialEq)]
pub enum SettingsError {
    #[error("시스템 오디오와 마이크 중 하나 이상은 켜야 합니다.")]
    NoAudioSource,
    #[error("자막 글자 크기는 {min}~{max}px 사이여야 합니다.", min = FONT_SIZE_RANGE_PX.start(), max = FONT_SIZE_RANGE_PX.end())]
    FontSizeOutOfRange,
    #[error("자막 배경 불투명도는 0과 1 사이여야 합니다.")]
    OpacityOutOfRange,
    #[error("번역과 요약에 쓸 모델을 골라 주세요.")]
    NoModelChosen,
    #[error("Ollama를 쓰려면 Ollama 주소를 입력해 주세요.")]
    NoOllamaUrl,
    #[error("Claude API 주소를 쓸 수 없습니다. {0}")]
    InvalidClaudeUrl(AddressProblem),
    #[error("음성 인식 모델을 내려받을 주소를 쓸 수 없습니다. {0}")]
    InvalidWhisperDownloadUrl(AddressProblem),
}

impl Settings {
    /// 저장하기 전에 호출한다. 문제가 있으면 사용자에게 보여줄 수 있는 오류를 돌려준다.
    pub fn validate(&self) -> Result<(), SettingsError> {
        if !self.audio.capture_system_audio && !self.audio.capture_microphone {
            return Err(SettingsError::NoAudioSource);
        }
        if !FONT_SIZE_RANGE_PX.contains(&self.overlay.font_size_px) {
            return Err(SettingsError::FontSizeOutOfRange);
        }
        if !(0.0..=1.0).contains(&self.overlay.background_opacity) {
            return Err(SettingsError::OpacityOutOfRange);
        }
        let llm_choices = [&self.translation, &self.summary];
        if llm_choices
            .iter()
            .any(|choice| choice.model.trim().is_empty())
        {
            return Err(SettingsError::NoModelChosen);
        }
        let uses_ollama = llm_choices
            .iter()
            .any(|choice| choice.provider == LlmProvider::Ollama);
        if uses_ollama && self.ollama_url.trim().is_empty() {
            return Err(SettingsError::NoOllamaUrl);
        }
        // 두 주소는 비워 두면 기본값을 쓴다. 적어 넣은 경우에만 검사한다.
        if !self.claude_base_url.trim().is_empty() {
            // API 키를 함께 보내는 주소라 암호화되지 않은 연결은 받지 않는다.
            web_address::check(&self.claude_base_url, Encryption::Required)
                .map_err(SettingsError::InvalidClaudeUrl)?;
        }
        if !self.whisper_download_url.trim().is_empty() {
            web_address::check(&self.whisper_download_url, Encryption::Optional)
                .map_err(SettingsError::InvalidWhisperDownloadUrl)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_are_valid() {
        assert_eq!(Settings::default().validate(), Ok(()));
    }

    #[test]
    fn survives_a_json_round_trip() {
        let settings = Settings {
            output_dir: Some(PathBuf::from("/tmp/meetings")),
            whisper_model: WhisperModel::Base,
            ..Settings::default()
        };

        let json = serde_json::to_string(&settings).unwrap();
        let restored: Settings = serde_json::from_str(&json).unwrap();

        assert_eq!(restored, settings);
    }

    #[test]
    fn uses_camel_case_keys_that_the_frontend_expects() {
        let json = serde_json::to_value(Settings::default()).unwrap();

        assert_eq!(json["audio"]["captureSystemAudio"], true);
        assert_eq!(json["overlay"]["fontSizePx"], 24);
        assert!(json["whisperModel"].is_string());
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        // 예전 버전이 저장한, 필드가 일부만 있는 설정 파일.
        let old_file = r#"{ "audio": { "captureMicrophone": false } }"#;

        let settings: Settings = serde_json::from_str(old_file).unwrap();

        assert!(!settings.audio.capture_microphone);
        assert!(settings.audio.capture_system_audio);
        assert_eq!(settings.overlay, OverlaySettings::default());
    }

    #[test]
    fn whisper_model_is_written_in_kebab_case() {
        let json = serde_json::to_string(&WhisperModel::LargeV3Turbo).unwrap();

        assert_eq!(json, r#""large-v3-turbo""#);
    }

    #[test]
    fn rejects_settings_with_every_audio_source_off() {
        let mut settings = Settings::default();
        settings.audio.capture_system_audio = false;
        settings.audio.capture_microphone = false;

        assert_eq!(settings.validate(), Err(SettingsError::NoAudioSource));
    }

    #[test]
    fn translation_and_summary_default_to_claude() {
        let settings = Settings::default();

        assert_eq!(settings.translation.provider, LlmProvider::Claude);
        assert_eq!(settings.translation.model, "claude-opus-5-5");
        assert_eq!(settings.summary, settings.translation);
        assert_eq!(settings.ollama_url, "http://localhost:11434");
    }

    #[test]
    fn translation_and_summary_can_use_different_models() {
        let json = r#"{
            "translation": { "provider": "ollama", "model": "qwen3:8b" },
            "summary": { "provider": "claude", "model": "claude-sonnet-5-5" }
        }"#;

        let settings: Settings = serde_json::from_str(json).unwrap();

        assert_eq!(settings.translation.provider, LlmProvider::Ollama);
        assert_eq!(settings.translation.model, "qwen3:8b");
        assert_eq!(settings.summary.model, "claude-sonnet-5-5");
        assert_eq!(settings.validate(), Ok(()));
    }

    #[test]
    fn rejects_a_missing_model_name() {
        let mut settings = Settings::default();
        settings.summary.model = "  ".into();

        assert_eq!(settings.validate(), Err(SettingsError::NoModelChosen));
    }

    #[test]
    fn the_ollama_url_is_required_only_when_ollama_is_used() {
        let mut settings = Settings {
            ollama_url: String::new(),
            ..Settings::default()
        };
        assert_eq!(settings.validate(), Ok(()));

        settings.translation.provider = LlmProvider::Ollama;
        assert_eq!(settings.validate(), Err(SettingsError::NoOllamaUrl));
    }

    #[test]
    fn addresses_are_empty_by_default_so_old_settings_files_keep_working() {
        let old_file = r#"{ "ollamaUrl": "http://localhost:11434" }"#;

        let settings: Settings = serde_json::from_str(old_file).unwrap();

        assert_eq!(settings.claude_base_url, "");
        assert_eq!(settings.whisper_download_url, "");
        assert_eq!(settings.validate(), Ok(()));
    }

    #[test]
    fn a_gateway_address_with_a_path_is_accepted_for_claude() {
        let settings = Settings {
            claude_base_url: "https://llm-gateway.example.com/claude-code/v2".into(),
            ..Settings::default()
        };

        assert_eq!(settings.validate(), Ok(()));
        let json = serde_json::to_value(&settings).unwrap();
        assert_eq!(
            json["claudeBaseUrl"],
            "https://llm-gateway.example.com/claude-code/v2"
        );
    }

    #[test]
    fn rejects_a_claude_address_that_would_send_the_key_unencrypted() {
        let settings = Settings {
            claude_base_url: "http://llm-gateway.example.com".into(),
            ..Settings::default()
        };

        assert_eq!(
            settings.validate(),
            Err(SettingsError::InvalidClaudeUrl(
                AddressProblem::NotEncrypted
            ))
        );
    }

    #[test]
    fn rejects_a_claude_address_that_is_not_an_address() {
        let settings = Settings {
            claude_base_url: "llm-gateway.example.com".into(),
            ..Settings::default()
        };

        assert_eq!(
            settings.validate(),
            Err(SettingsError::InvalidClaudeUrl(
                AddressProblem::NotAnAddress
            ))
        );
    }

    #[test]
    fn a_model_mirror_may_use_plain_http_but_must_be_an_address() {
        let mut settings = Settings {
            whisper_download_url: "http://mirror.example.com/whisper".into(),
            ..Settings::default()
        };
        assert_eq!(settings.validate(), Ok(()));

        settings.whisper_download_url = "mirror".into();
        assert_eq!(
            settings.validate(),
            Err(SettingsError::InvalidWhisperDownloadUrl(
                AddressProblem::NotAnAddress
            ))
        );
    }

    #[test]
    fn every_model_has_a_file_name_and_a_size() {
        for model in WhisperModel::ALL {
            assert!(model.file_name().starts_with("ggml-"), "{model:?}");
            assert!(model.download_bytes() > 100_000_000, "{model:?}");
        }
    }

    #[test]
    fn rejects_out_of_range_overlay_values() {
        let mut too_small = Settings::default();
        too_small.overlay.font_size_px = 4;
        assert_eq!(too_small.validate(), Err(SettingsError::FontSizeOutOfRange));

        let mut too_opaque = Settings::default();
        too_opaque.overlay.background_opacity = 1.5;
        assert_eq!(too_opaque.validate(), Err(SettingsError::OpacityOutOfRange));
    }
}
