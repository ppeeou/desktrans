//! 어댑터: `desktrans_core::ports`의 trait을 실제 세계에 연결하는 구현.
//!
//! 여기 코드는 하드웨어나 파일에 직접 닿기 때문에 얇게 유지한다.
//! 판단이 필요한 로직은 `desktrans-core`에 두고, 어댑터는 "가져와서 넘겨주기"만 한다.

pub mod audio_device;
pub mod audio_wav;
pub mod keychain;
pub mod llm_claude;
pub mod llm_ollama;
pub mod store_fs;
pub mod system_clock;
pub mod whisper;
pub mod whisper_model;

use std::path::Path;

use desktrans_core::audio::AudioOrigin;
use desktrans_core::ports::{AudioSource, Llm};
use desktrans_core::settings::{AudioSettings, LlmChoice, LlmProvider, Settings};

use audio_device::DeviceAudioSource;
use audio_wav::WavFileSource;
use llm_claude::ClaudeLlm;
use llm_ollama::OllamaLlm;

/// 받아쓸 오디오 소스들을 준비한다.
///
/// 보통은 설정에서 켜 둔 실제 장치들이다. `input_wav`가 있으면(`--input-wav` 옵션)
/// 장치 대신 그 파일을 시스템 오디오인 것처럼 재생 속도에 맞춰 흘려 넣는다.
pub fn audio_sources(
    settings: &AudioSettings,
    input_wav: Option<&Path>,
) -> Vec<(AudioOrigin, Box<dyn AudioSource>)> {
    if let Some(path) = input_wav {
        let playback = WavFileSource::new(path.to_path_buf()).in_real_time();
        return vec![(AudioOrigin::SystemAudio, Box::new(playback))];
    }

    let enabled = [
        (AudioOrigin::SystemAudio, settings.capture_system_audio),
        (AudioOrigin::Microphone, settings.capture_microphone),
    ];
    enabled
        .into_iter()
        .filter(|(_, is_enabled)| *is_enabled)
        .map(|(origin, _)| {
            let source: Box<dyn AudioSource> = Box::new(DeviceAudioSource::new(origin));
            (origin, source)
        })
        .collect()
}

/// 고른 서비스와 모델(`choice`)로 언어 모델을 준비한다.
/// 서비스에 연결할 주소는 `settings`에서 가져온다.
pub fn llm_for(choice: &LlmChoice, settings: &Settings) -> Box<dyn Llm> {
    match choice.provider {
        LlmProvider::Claude => Box::new(ClaudeLlm::new(
            keychain::claude_api_key(),
            choice.model.clone(),
            &settings.claude_base_url,
        )),
        LlmProvider::Ollama => Box::new(OllamaLlm::new(
            settings.ollama_url.clone(),
            choice.model.clone(),
        )),
    }
}
