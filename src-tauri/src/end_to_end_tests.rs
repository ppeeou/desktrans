//! 실제 Whisper와 실제 Ollama로 회의 하나를 처음부터 끝까지 돌려 보는 테스트.
//!
//! 화면(Tauri) 없이 돌기 때문에 켜 둔 앱이나 저장된 설정을 건드리지 않는다.
//! 모델이 필요하므로 평소 `cargo test`에서는 건너뛴다. 직접 돌리려면:
//!
//! ```sh
//! DESKTRANS_TEST_MODEL=ggml-large-v3-turbo-q5_0.bin \
//! DESKTRANS_TEST_ENGLISH_WAV=talk.wav \
//! DESKTRANS_TEST_OLLAMA_MODEL=qwen3:8b \
//!   cargo test -p desktrans end_to_end -- --ignored --nocapture
//! ```

use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use desktrans_core::audio::AudioOrigin;
use desktrans_core::interpreter::InterpreterEvent;
use desktrans_core::llm::ollama;
use desktrans_core::meeting::{LiveMeeting, MeetingOutcome, MeetingParts};
use desktrans_core::pipeline::{TranscriptionEvent, TranscriptionOptions};
use desktrans_core::ports::AudioSource;
use desktrans_core::speech_detector::EnergySpeechDetector;
use desktrans_core::summarize::SummaryOptions;
use desktrans_core::translate::TranslationEvent;

use crate::adapters::audio_wav::WavFileSource;
use crate::adapters::llm_ollama::OllamaLlm;
use crate::adapters::store_fs::FsMeetingStore;
use crate::adapters::system_clock::SystemClock;
use crate::adapters::whisper::WhisperTranscriber;

#[test]
#[ignore = "Whisper 모델, 영어 음성 WAV, 실행 중인 Ollama가 필요하다"]
fn a_recorded_talk_becomes_a_transcript_of_whole_translated_sentences() {
    let whisper_model = PathBuf::from(env::var("DESKTRANS_TEST_MODEL").unwrap());
    let recording = PathBuf::from(env::var("DESKTRANS_TEST_ENGLISH_WAV").unwrap());
    let ollama_model = env::var("DESKTRANS_TEST_OLLAMA_MODEL").unwrap();
    let new_llm = || OllamaLlm::new(ollama::DEFAULT_URL.to_string(), ollama_model.clone());
    let output = tempfile::tempdir().unwrap();

    // 무슨 일이 어떤 순서로 일어났는지 적어 둔다.
    let log = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&log);
    let source: Box<dyn AudioSource> = Box::new(WavFileSource::new(recording));
    let parts = MeetingParts {
        sources: vec![(AudioOrigin::SystemAudio, source)],
        new_detector: Box::new(|| Box::new(EnergySpeechDetector::default())),
        transcriber: Box::new(WhisperTranscriber::load(&whisper_model).unwrap()),
        transcription_options: TranscriptionOptions {
            skip_microphone_echo: true,
            interim_every: Some(Duration::from_secs(1)),
            report_lag: false,
        },
        translator: Box::new(new_llm()),
        store: Arc::new(FsMeetingStore::new(output.path().to_path_buf())),
        clock: Arc::new(SystemClock),
    };
    let meeting = LiveMeeting::start(parts, move |event| {
        let line = match event {
            InterpreterEvent::Transcription(TranscriptionEvent::Heard(utterance)) => {
                format!("절 {}: {}", utterance.id, utterance.text)
            }
            InterpreterEvent::Transcription(TranscriptionEvent::Merged {
                replaced_ids,
                sentence,
            }) => format!(
                "합침 {replaced_ids:?} → 문장 {}: {}",
                sentence.id, sentence.text
            ),
            InterpreterEvent::Translation(TranslationEvent::Finished { utterance_id, text }) => {
                format!("번역 {utterance_id}: {text}")
            }
            InterpreterEvent::Translation(TranslationEvent::Failed {
                utterance_id,
                error,
            }) => {
                format!("번역 실패 {utterance_id}: {error}")
            }
            _ => return,
        };
        sink.lock().unwrap().push(line);
    })
    .unwrap();

    // 녹음 파일이 다 재생될 때까지 기다린 뒤 끝낸다(파일은 최대한 빨리 읽힌다).
    std::thread::sleep(Duration::from_secs(1));
    let options = SummaryOptions {
        max_section_chars: Some(12_000),
        min_words: 40,
    };
    let outcome = meeting.finish(&new_llm(), options).unwrap();

    println!("── 일어난 일 ──\n{}", log.lock().unwrap().join("\n"));
    let MeetingOutcome::Saved(saved) = outcome else {
        panic!("받아쓴 말이 있어야 한다");
    };
    let folder = output.path().join(&saved.folder);
    let transcript = fs::read_to_string(folder.join("회의록.md")).unwrap();
    println!("── 폴더: {} ──\n{transcript}", saved.folder);
    println!("── 요약 ──\n{}", saved.summary.clone().unwrap_or_default());

    assert!(!saved.folder.ends_with("진행중"));
    assert!(transcript.contains("\n> "), "번역된 줄이 하나도 없다");
    assert_eq!(saved.summary_error, None);
}

/// 실제 속도로 들어오는 말을 실제 Whisper가 제때 받아쓰는지 본다.
/// 고른 모델이 이 PC에서 실시간을 따라가는지 확인하는 데도 쓸 수 있다.
#[test]
#[ignore = "Whisper 모델과 영어 음성 WAV가 필요하다. 녹음 길이만큼 걸린다"]
fn a_talk_played_at_real_speed_is_transcribed_without_falling_behind() {
    use desktrans_core::pipeline::LiveTranscription;

    let whisper_model = PathBuf::from(env::var("DESKTRANS_TEST_MODEL").unwrap());
    let recording = PathBuf::from(env::var("DESKTRANS_TEST_ENGLISH_WAV").unwrap());
    let length = {
        let wav = hound::WavReader::open(&recording).unwrap();
        Duration::from_secs_f64(f64::from(wav.duration()) / f64::from(wav.spec().sample_rate))
    };

    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    let source: Box<dyn AudioSource> = Box::new(WavFileSource::new(recording).in_real_time());
    let transcription = LiveTranscription::start(
        vec![(AudioOrigin::SystemAudio, source)],
        || Box::new(EnergySpeechDetector::default()),
        Box::new(WhisperTranscriber::load(&whisper_model).unwrap()),
        TranscriptionOptions {
            skip_microphone_echo: true,
            interim_every: Some(Duration::from_secs(1)),
            report_lag: true,
        },
        move |event| sink.lock().unwrap().push(event),
    )
    .unwrap();

    // 녹음이 다 재생될 때까지 기다린 뒤 끝낸다.
    std::thread::sleep(length + Duration::from_secs(1));
    transcription.finish();

    let events = events.lock().unwrap().clone();
    let heard: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            TranscriptionEvent::Heard(utterance) => Some(utterance.text.as_str()),
            _ => None,
        })
        .collect();
    println!("── 받아쓴 절 ({length:?} 분량) ──\n{}", heard.join("\n"));

    assert!(!heard.is_empty(), "받아쓴 말이 있어야 한다");
    assert!(
        !events.contains(&TranscriptionEvent::FallingBehind),
        "받아쓰기가 소리를 따라가지 못했다"
    );
}

/// 짧은 말이 이어질 때, 번역 모델이 앞 줄의 번역을 베끼지 않고 줄마다 새로 번역하는지 본다.
/// (실제로 겪은 문제: 모든 번역이 첫 줄의 번역으로 시작하고, 뒤로 갈수록 직전 번역을 되풀이했다.)
#[test]
#[ignore = "실행 중인 Ollama가 필요하다"]
fn short_lines_in_a_row_are_each_translated_on_their_own() {
    use desktrans_core::pipeline::Utterance;
    use desktrans_core::ports::Language;
    use desktrans_core::translate::LiveTranslation;

    let ollama_model = env::var("DESKTRANS_TEST_OLLAMA_MODEL").unwrap();
    let lines = [
        "Lord",
        "I'm...",
        "let me try to see myself",
        "I made it through this to myself.",
        "Ahem.",
        "Let me introduce myself",
    ];
    let translations = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&translations);
    let translation = LiveTranslation::start(
        Box::new(OllamaLlm::new(
            ollama::DEFAULT_URL.to_string(),
            ollama_model,
        )),
        move |event| {
            if let TranslationEvent::Finished { text, .. } = event {
                sink.lock().unwrap().push(text);
            }
        },
    )
    .unwrap();
    let queue = translation.queue();
    for (index, line) in lines.iter().enumerate() {
        queue.translate(&Utterance {
            id: index as u64 + 1,
            origin: AudioOrigin::Microphone,
            text: line.to_string(),
            language: Language::English,
            started_after: Duration::ZERO,
        });
    }
    drop(queue);
    translation.finish();

    let translations = translations.lock().unwrap().clone();
    for (line, translation) in lines.iter().zip(&translations) {
        println!("{line}  →  {translation}");
    }
    assert_eq!(translations.len(), lines.len());
    let last = translations.last().unwrap();
    assert!(
        last.contains("소개"),
        "마지막 줄이 자기소개로 번역되지 않았다: {last}"
    );
    for (earlier, later) in translations.iter().zip(translations.iter().skip(1)) {
        assert_ne!(earlier, later, "앞 줄의 번역을 그대로 되풀이했다");
    }
}
