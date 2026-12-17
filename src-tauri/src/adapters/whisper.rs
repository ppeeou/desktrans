//! Whisper로 발화를 받아쓰는 어댑터.
//!
//! `whisper-rs`(whisper.cpp 바인딩)를 쓴다. 모델 파일은 `whisper_model`이 준비한다.
//! 언어는 Whisper가 발화마다 스스로 판단하게 둔다. 그 결과로 "영어면 번역" 여부를 정한다.

use std::path::Path;

use desktrans_core::audio::mono16k::TARGET_SAMPLE_RATE;
use desktrans_core::ports::{Language, TranscribeError, Transcriber, Transcription};
use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState,
};

/// whisper.cpp는 1초보다 짧은 소리를 받으면 아무것도 내놓지 않는다.
/// 그래서 짧은 발화는 뒤에 무음을 붙여 이 길이로 맞춘다.
const SHORTEST_INPUT_SAMPLES: usize = TARGET_SAMPLE_RATE as usize * 11 / 10;

pub struct WhisperTranscriber {
    /// 모델을 쥐고 있으며, 받아쓰기에 쓰는 작업 공간을 재사용한다.
    state: WhisperState,
}

impl WhisperTranscriber {
    /// 모델 파일을 읽어 들인다. 모델 크기에 따라 몇 초가 걸린다.
    pub fn load(model_path: &Path) -> Result<Self, TranscribeError> {
        // whisper.cpp가 터미널에 쏟아내는 진행 로그를 끈다.
        whisper_rs::install_logging_hooks();

        let model_path = model_path
            .to_str()
            .ok_or_else(|| TranscribeError("모델 파일 경로를 읽을 수 없습니다.".into()))?;
        let state =
            WhisperContext::new_with_params(model_path, WhisperContextParameters::default())
                .and_then(|context| context.create_state())
                .map_err(|error| TranscribeError(format!("모델을 불러올 수 없습니다: {error}")))?;
        Ok(Self { state })
    }
}

impl Transcriber for WhisperTranscriber {
    fn transcribe(&mut self, samples: &[f32]) -> Result<Transcription, TranscribeError> {
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_language(Some("auto"));
        // 발화마다 독립적으로 받아쓴다. 앞 발화의 오인식이 다음으로 번지지 않게 한다.
        params.set_no_context(true);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);

        let mut padded;
        let samples = if samples.len() < SHORTEST_INPUT_SAMPLES {
            padded = samples.to_vec();
            padded.resize(SHORTEST_INPUT_SAMPLES, 0.0);
            &padded
        } else {
            samples
        };

        self.state
            .full(params, samples)
            .map_err(|error| TranscribeError(error.to_string()))?;

        let text: String = self
            .state
            .as_iter()
            .filter_map(|segment| Some(segment.to_str_lossy().ok()?.into_owned()))
            .collect();
        let language_code =
            whisper_rs::get_lang_str(self.state.full_lang_id_from_state()).unwrap_or("unknown");
        Ok(Transcription {
            text,
            language: Language::from_code(language_code),
        })
    }
}

/// 실제 모델 파일이 필요한 테스트. 평소 `cargo test`에서는 건너뛴다.
///
/// 직접 돌리려면 모델과 영어 음성 WAV(16kHz 모노)를 준비하고:
/// `DESKTRANS_TEST_MODEL=ggml-base.bin DESKTRANS_TEST_WAV=hello.wav \
///   cargo test -p desktrans whisper -- --ignored --nocapture`
#[cfg(test)]
mod model_tests {
    use std::env;
    use std::path::PathBuf;

    use super::*;

    #[test]
    #[ignore = "Whisper 모델 파일과 음성 WAV가 필요하다"]
    fn transcribes_english_speech_and_detects_the_language() {
        let model = PathBuf::from(env::var("DESKTRANS_TEST_MODEL").unwrap());
        let wav = env::var("DESKTRANS_TEST_WAV").unwrap();
        let samples: Vec<f32> = hound::WavReader::open(wav)
            .unwrap()
            .into_samples::<i16>()
            .map(|sample| f32::from(sample.unwrap()) / 32_768.0)
            .collect();

        let transcription = WhisperTranscriber::load(&model)
            .unwrap()
            .transcribe(&samples)
            .unwrap();

        println!("받아쓴 글: {}", transcription.text);
        assert_eq!(transcription.language, Language::English);
        assert!(transcription.text.split_whitespace().count() >= 3);
    }
}
