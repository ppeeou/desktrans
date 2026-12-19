//! 실시간 통역: 받아쓰기와 번역을 하나로 묶는다.
//!
//! ```text
//! 오디오 ─▶ [받아쓰기] ─발화─▶ on_event
//!                         └─영어면─▶ [번역] ─번역─▶ on_event
//! ```
//!
//! 절 단위로 나간 말이 한 문장으로 합쳐지면, 그 문장 전체를 다시 번역하게 한다.
//!
//! 받아쓰기와 번역은 각자의 스레드에서 돈다(`pipeline`, `translate` 참고).
//! 여기서는 둘을 이어 주고, 끌 때 올바른 순서로 마무리하는 일만 한다.

use std::sync::Arc;

use crate::audio::AudioOrigin;
use crate::pipeline::{LiveTranscription, TranscriptionEvent, TranscriptionOptions};
use crate::ports::{AudioError, AudioSource, Llm, SpeechDetector, Transcriber};
use crate::translate::{LiveTranslation, TranslationEvent, needs_translation};

#[derive(Debug, Clone, PartialEq)]
pub enum InterpreterEvent {
    Transcription(TranscriptionEvent),
    Translation(TranslationEvent),
}

/// 진행 중인 실시간 통역.
pub struct LiveInterpreter {
    transcription: LiveTranscription,
    translation: LiveTranslation,
}

impl LiveInterpreter {
    /// 캡처, 받아쓰기, 번역을 모두 시작한다.
    /// 발화가 받아써지거나 번역이 진행될 때마다 `on_event`가 불린다(두 스레드에서 불릴 수 있다).
    pub fn start(
        sources: Vec<(AudioOrigin, Box<dyn AudioSource>)>,
        new_detector: impl Fn() -> Box<dyn SpeechDetector>,
        transcriber: Box<dyn Transcriber>,
        translator: Box<dyn Llm>,
        options: TranscriptionOptions,
        on_event: impl Fn(InterpreterEvent) + Send + Sync + 'static,
    ) -> Result<Self, AudioError> {
        let on_event = Arc::new(on_event);

        let report = Arc::clone(&on_event);
        let translation = LiveTranslation::start(translator, move |event| {
            report(InterpreterEvent::Translation(event));
        })
        .map_err(|error| AudioError::CaptureFailed(error.to_string()))?;

        let translation_queue = translation.queue();
        let transcription =
            LiveTranscription::start(sources, new_detector, transcriber, options, move |event| {
                match &event {
                    TranscriptionEvent::Heard(utterance) if needs_translation(utterance) => {
                        translation_queue.translate(utterance);
                    }
                    TranscriptionEvent::Merged {
                        replaced_ids,
                        sentence,
                    } if needs_translation(sentence) => {
                        translation_queue.retranslate_as_one(sentence, replaced_ids);
                    }
                    _ => {}
                }
                on_event(InterpreterEvent::Transcription(event));
            })?;

        Ok(Self {
            transcription,
            translation,
        })
    }

    /// 캡처를 멈추고, 이미 받은 소리를 끝까지 받아쓰고 번역한 뒤 돌아온다.
    pub fn finish(self) {
        // 순서가 중요하다. 받아쓰기가 먼저 끝나야 마지막 발화까지 번역 대기열에 들어간다.
        self.transcription.finish();
        self.translation.finish();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::audio::{AudioChunk, AudioFormat};
    use crate::ports::{Language, Transcription};
    use crate::testing::{FakeAudioSource, FakeLlm, FakeTranscriber, LoudIsSpeech};

    const OPTIONS: TranscriptionOptions = TranscriptionOptions {
        skip_microphone_echo: false,
        interim_every: None,
        report_lag: false,
    };

    /// 말 한마디씩이 들어 있는 소리. 마디 사이는 1.5초씩 쉰다.
    fn audio_with_utterances(count: usize) -> Box<dyn AudioSource> {
        let format = AudioFormat {
            sample_rate: 16_000,
            channels: 1,
        };
        let chunks = (0..count)
            .flat_map(|_| {
                [
                    AudioChunk {
                        format,
                        samples: vec![1.0; 16_000],
                    },
                    AudioChunk {
                        format,
                        samples: vec![0.0; 24_000],
                    },
                ]
            })
            .collect();
        Box::new(FakeAudioSource::playing(chunks))
    }

    /// 통역을 처음부터 끝까지 돌리고, 나온 이벤트를 "무엇이 일어났나"의 짧은 글로 돌려준다.
    fn interpret(
        utterances: usize,
        transcriber: FakeTranscriber,
        translator: FakeLlm,
    ) -> Vec<String> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&log);
        LiveInterpreter::start(
            vec![(AudioOrigin::SystemAudio, audio_with_utterances(utterances))],
            || Box::new(LoudIsSpeech),
            Box::new(transcriber),
            Box::new(translator),
            OPTIONS,
            move |event| {
                let line = match event {
                    InterpreterEvent::Transcription(TranscriptionEvent::Heard(utterance)) => {
                        format!("들음 {}: {}", utterance.id, utterance.text)
                    }
                    InterpreterEvent::Translation(TranslationEvent::Finished {
                        utterance_id,
                        text,
                    }) => format!("번역 {utterance_id}: {text}"),
                    _ => return,
                };
                sink.lock().unwrap().push(line);
            },
        )
        .unwrap()
        .finish();
        let mut log = log.lock().unwrap().clone();
        // 받아쓰기와 번역은 서로 다른 스레드라 섞이는 순서가 매번 다를 수 있다.
        log.sort();
        log
    }

    #[test]
    fn english_utterances_are_heard_and_then_translated() {
        let log = interpret(
            2,
            FakeTranscriber::saying(&["Good morning.", "Let's start."]),
            FakeLlm::replying(&["좋은 아침입니다.", "시작하죠."]),
        );

        assert_eq!(
            log,
            [
                "들음 1: Good morning.",
                "들음 2: Let's start.",
                "번역 1: 좋은 아침입니다.",
                "번역 2: 시작하죠.",
            ]
        );
    }

    #[test]
    fn korean_utterances_are_heard_but_not_sent_for_translation() {
        let korean = Ok(Transcription {
            text: "네, 알겠습니다.".into(),
            language: Language::Korean,
        });
        // 번역을 요청하면 답이 없는 가짜 모델이 패닉한다.
        let translator_that_must_not_be_called = FakeLlm::replying(&[]);

        let log = interpret(
            1,
            FakeTranscriber::returning(vec![korean]),
            translator_that_must_not_be_called,
        );

        assert_eq!(log, ["들음 1: 네, 알겠습니다."]);
    }

    #[test]
    fn finishing_waits_for_the_last_translation() {
        // 말하던 도중에 끝나는 소리(뒤에 쉼이 없다).
        let cut_off: Box<dyn AudioSource> = Box::new(FakeAudioSource::playing(vec![AudioChunk {
            format: AudioFormat {
                sample_rate: 16_000,
                channels: 1,
            },
            samples: vec![1.0; 16_000],
        }]));
        let log = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&log);

        LiveInterpreter::start(
            vec![(AudioOrigin::SystemAudio, cut_off)],
            || Box::new(LoudIsSpeech),
            Box::new(FakeTranscriber::saying(&["One more thing"])),
            Box::new(FakeLlm::replying(&["한 가지 더"])),
            OPTIONS,
            move |event| {
                if let InterpreterEvent::Translation(TranslationEvent::Finished { text, .. }) =
                    event
                {
                    sink.lock().unwrap().push(text);
                }
            },
        )
        .unwrap()
        .finish();

        assert_eq!(*log.lock().unwrap(), ["한 가지 더"]);
    }
}
