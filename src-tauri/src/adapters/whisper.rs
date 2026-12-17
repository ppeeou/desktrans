//! Whisper로 발화를 받아쓰는 어댑터.
//!
//! `whisper-rs`(whisper.cpp 바인딩)를 쓴다. 모델 파일은 `whisper_model`이 준비한다.
//!
//! 받아쓰기는 두 걸음이다.
//! 1. 소리가 영어인지 한국어인지 고른다. Whisper는 백 가지 언어의 가능성을 내놓는데,
//!    그중 영어와 한국어의 값만 비교한다. 이 앱이 다루는 언어가 그 둘뿐이기 때문이다.
//! 2. 고른 언어로 받아쓴다. Whisper가 언어를 스스로 정하게 두면 숨소리나 잡음을 중국어나
//!    일본어 글자로 받아쓰는 일이 생긴다.
//!
//! 고른 언어는 "영어면 번역" 여부를 정하는 데도 쓰인다.

use std::path::Path;

use desktrans_core::audio::mono16k::TARGET_SAMPLE_RATE;
use desktrans_core::ports::{Language, TranscribeError, Transcriber, Transcription};
use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperError,
    WhisperState,
};

/// whisper.cpp는 1초보다 짧은 소리를 받으면 아무것도 내놓지 않는다.
/// 그래서 짧은 발화는 뒤에 무음을 붙여 이 길이로 맞춘다.
const SHORTEST_INPUT_SAMPLES: usize = TARGET_SAMPLE_RATE as usize * 11 / 10;

/// 언어를 고를 때 쓰는 CPU 스레드 수.
const LANGUAGE_DETECTION_THREADS: usize = 4;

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

    /// 소리가 영어와 한국어 중 어느 쪽에 가까운지 고른다.
    fn spoken_language(&mut self, samples: &[f32]) -> Result<Language, WhisperError> {
        self.state.pcm_to_mel(samples, LANGUAGE_DETECTION_THREADS)?;
        let (_, probabilities) = self.state.lang_detect(0, LANGUAGE_DETECTION_THREADS)?;
        let probability_of = |language: Language| {
            whisper_rs::get_lang_id(language.code())
                .and_then(|id| probabilities.get(usize::try_from(id).ok()?).copied())
                .unwrap_or(0.0)
        };
        Ok(Language::more_likely(
            probability_of(Language::English),
            probability_of(Language::Korean),
        ))
    }
}

impl Transcriber for WhisperTranscriber {
    fn transcribe(&mut self, samples: &[f32]) -> Result<Transcription, TranscribeError> {
        let mut padded;
        let samples = if samples.len() < SHORTEST_INPUT_SAMPLES {
            padded = samples.to_vec();
            padded.resize(SHORTEST_INPUT_SAMPLES, 0.0);
            &padded
        } else {
            samples
        };

        let language = self.spoken_language(samples).map_err(failed)?;

        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_language(Some(language.code()));
        // 발화마다 독립적으로 받아쓴다. 앞 발화의 오인식이 다음으로 번지지 않게 한다.
        params.set_no_context(true);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        self.state.full(params, samples).map_err(failed)?;

        let text: String = self
            .state
            .as_iter()
            .filter_map(|segment| Some(segment.to_str_lossy().ok()?.into_owned()))
            .collect();
        Ok(Transcription { text, language })
    }
}

fn failed(error: WhisperError) -> TranscribeError {
    TranscribeError(error.to_string())
}

/// 실제 모델 파일이 필요한 테스트. 평소 `cargo test`에서는 건너뛴다.
///
/// 직접 돌리려면 모델과 음성 WAV(16kHz 모노)들을 준비하고:
/// ```sh
/// DESKTRANS_TEST_MODEL=ggml-base.bin \
/// DESKTRANS_TEST_ENGLISH_WAV=hello.wav DESKTRANS_TEST_KOREAN_WAV=annyeong.wav \
///   cargo test -p desktrans model_tests -- --ignored --nocapture
/// ```
#[cfg(test)]
mod model_tests {
    use std::env;
    use std::path::PathBuf;

    use super::*;

    /// 환경 변수가 가리키는 WAV를 받아쓴다.
    fn transcribe_wav_from(variable: &str) -> Transcription {
        let model = PathBuf::from(env::var("DESKTRANS_TEST_MODEL").unwrap());
        let samples = samples_of(&env::var(variable).unwrap());
        let transcription = WhisperTranscriber::load(&model)
            .unwrap()
            .transcribe(&samples)
            .unwrap();
        println!("받아쓴 글({variable}): {}", transcription.text);
        transcription
    }

    fn samples_of(wav_path: &str) -> Vec<f32> {
        hound::WavReader::open(wav_path)
            .unwrap()
            .into_samples::<i16>()
            .map(|sample| f32::from(sample.unwrap()) / 32_768.0)
            .collect()
    }

    fn is_hangul(character: char) -> bool {
        ('가'..='힣').contains(&character)
    }

    #[test]
    #[ignore = "Whisper 모델 파일과 영어 음성 WAV가 필요하다"]
    fn english_speech_is_transcribed_as_english() {
        let transcription = transcribe_wav_from("DESKTRANS_TEST_ENGLISH_WAV");

        assert_eq!(transcription.language, Language::English);
        assert!(transcription.text.split_whitespace().count() >= 3);
        assert!(!transcription.text.chars().any(is_hangul));
    }

    #[test]
    #[ignore = "Whisper 모델 파일과 한국어 음성 WAV가 필요하다"]
    fn korean_speech_is_transcribed_as_korean() {
        let transcription = transcribe_wav_from("DESKTRANS_TEST_KOREAN_WAV");

        assert_eq!(transcription.language, Language::Korean);
        assert!(transcription.text.chars().any(is_hangul));
    }

    #[test]
    #[ignore = "Whisper 모델 파일이 필요하다"]
    fn a_sound_that_is_not_speech_never_comes_out_in_a_third_language() {
        let model = PathBuf::from(env::var("DESKTRANS_TEST_MODEL").unwrap());
        // 숨소리를 닮은 낮은 잡음 2초. 예전에는 이런 소리가 중국어 글자로 받아써졌다.
        let breath_like_noise: Vec<f32> = (0..2 * TARGET_SAMPLE_RATE)
            .map(|index| {
                let wobble = (index as f32 * 0.013).sin() * (index as f32 * 0.37).sin();
                wobble * 0.05
            })
            .collect();

        let transcription = WhisperTranscriber::load(&model)
            .unwrap()
            .transcribe(&breath_like_noise)
            .unwrap();

        println!("받아쓴 글(잡음): {:?}", transcription.text);
        let is_cjk_ideograph = |character: char| ('\u{4E00}'..='\u{9FFF}').contains(&character);
        let is_kana = |character: char| ('\u{3040}'..='\u{30FF}').contains(&character);
        assert!(
            !transcription
                .text
                .chars()
                .any(|character| is_cjk_ideograph(character) || is_kana(character))
        );
    }
}
