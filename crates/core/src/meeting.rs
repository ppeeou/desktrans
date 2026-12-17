//! 회의 한 번: 번역을 켠 순간부터 끌 때까지, 그리고 끈 뒤의 정리.
//!
//! - 켜면 `날짜_시각_진행중` 폴더를 만들고 실시간 통역을 시작한다.
//! - 발화가 받아써지거나 번역될 때마다 `회의록.md`를 다시 쓴다. 회의 도중에 앱이 죽어도
//!   그때까지의 기록은 남는다.
//! - 끄면 회의록을 요약해 `요약.md`를 쓰고, 폴더 이름을 요약에서 나온 제목으로 바꾼다.
//!   아무 말도 없었다면 폴더를 지운다.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use chrono::NaiveDateTime;
use thiserror::Error;

use crate::audio::AudioOrigin;
use crate::folder_name::{finished_folder_name, in_progress_folder_name, unused_name};
use crate::interpreter::{InterpreterEvent, LiveInterpreter};
use crate::pipeline::{TranscriptionEvent, TranscriptionOptions};
use crate::ports::{
    AudioError, AudioSource, Clock, Llm, LlmError, MeetingStore, SpeechDetector, StoreError,
    Transcriber,
};
use crate::summarize::{UNTITLED, summarize};
use crate::transcript_md::{
    SUMMARY_FILE, TRANSCRIPT_FILE, TranscriptEntry, summary_markdown, transcript_markdown,
};
use crate::translate::TranslationEvent;

/// 회의를 시작하는 데 필요한 부품들.
pub struct MeetingParts {
    pub sources: Vec<(AudioOrigin, Box<dyn AudioSource>)>,
    /// 소스마다 한 번씩 불려 말소리 감지기를 만든다.
    pub new_detector: Box<dyn Fn() -> Box<dyn SpeechDetector>>,
    pub transcriber: Box<dyn Transcriber>,
    pub transcription_options: TranscriptionOptions,
    pub translator: Box<dyn Llm>,
    pub store: Arc<dyn MeetingStore>,
    pub clock: Arc<dyn Clock>,
}

#[derive(Debug, Clone, PartialEq, Error)]
pub enum MeetingError {
    #[error(transparent)]
    Audio(#[from] AudioError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// 회의를 끝낸 결과.
#[derive(Debug, Clone, PartialEq)]
pub enum MeetingOutcome {
    /// 받아쓴 말이 하나도 없어서 아무것도 남기지 않았다.
    NothingSaid,
    Saved(SavedMeeting),
}

#[derive(Debug, Clone, PartialEq)]
pub struct SavedMeeting {
    /// 회의록이 저장된 폴더의 이름.
    pub folder: String,
    pub title: String,
    /// `요약.md`의 내용. 요약하지 못했으면 없다.
    pub summary: Option<String>,
    /// 요약하지 못한 이유. 이 경우에도 회의록은 저장되어 있다.
    pub summary_error: Option<LlmError>,
}

/// 진행 중인 회의.
pub struct LiveMeeting {
    interpreter: LiveInterpreter,
    record: Arc<Mutex<Record>>,
    store: Arc<dyn MeetingStore>,
}

impl LiveMeeting {
    /// 회의 폴더를 만들고 실시간 통역을 시작한다.
    /// 발화가 받아써지거나 번역이 진행될 때마다 `on_event`가 불린다(화면 표시용).
    pub fn start(
        parts: MeetingParts,
        on_event: impl Fn(InterpreterEvent) + Send + Sync + 'static,
    ) -> Result<Self, MeetingError> {
        let started_at = parts.clock.now();
        let folder = unused_name(&in_progress_folder_name(started_at), |name| {
            parts.store.folder_exists(name)
        });
        parts.store.create_folder(&folder)?;

        let record = Arc::new(Mutex::new(Record {
            folder,
            started_at,
            entries: Vec::new(),
        }));
        let store = Arc::clone(&parts.store);
        lock(&record).save_transcript(store.as_ref())?;

        let record_for_events = Arc::clone(&record);
        let store_for_events = Arc::clone(&store);
        let interpreter = LiveInterpreter::start(
            parts.sources,
            parts.new_detector,
            parts.transcriber,
            parts.translator,
            parts.transcription_options,
            move |event| {
                let mut record = lock(&record_for_events);
                if record.note(&event) {
                    // 디스크가 가득 찼더라도 통역은 계속한다. 끌 때 한 번 더 저장을 시도한다.
                    let _ = record.save_transcript(store_for_events.as_ref());
                }
                drop(record);
                on_event(event);
            },
        );
        let interpreter = match interpreter {
            Ok(interpreter) => interpreter,
            Err(error) => {
                // 시작하지 못했으니 방금 만든 빈 폴더를 남기지 않는다.
                let _ = store.remove_folder(&lock(&record).folder);
                return Err(error.into());
            }
        };

        Ok(Self {
            interpreter,
            record,
            store,
        })
    }

    /// 회의를 끝낸다. 남은 소리를 끝까지 받아쓰고 번역한 뒤, 요약을 쓰고 폴더 이름을 정한다.
    ///
    /// `max_section_chars`는 요약 모델이 한 번에 읽을 수 있는 양이 적을 때 준다(`summarize` 참고).
    pub fn finish(
        self,
        summarizer: &dyn Llm,
        max_section_chars: Option<usize>,
    ) -> Result<MeetingOutcome, StoreError> {
        self.interpreter.finish();
        let record = lock(&self.record);
        let store = self.store.as_ref();

        if record.entries.is_empty() {
            store.remove_folder(&record.folder)?;
            return Ok(MeetingOutcome::NothingSaid);
        }
        record.save_transcript(store)?;

        let (title, summary, summary_error) =
            match summarize(summarizer, &record.transcript_entries(), max_section_chars) {
                Ok(summary) => {
                    let markdown =
                        summary_markdown(record.started_at, &summary.title, &summary.body);
                    store.write_file(&record.folder, SUMMARY_FILE, &markdown)?;
                    (summary.title, Some(markdown), None)
                }
                Err(error) => (UNTITLED.to_string(), None, Some(error)),
            };

        let folder = unused_name(&finished_folder_name(record.started_at, &title), |name| {
            store.folder_exists(name)
        });
        store.rename_folder(&record.folder, &folder)?;

        Ok(MeetingOutcome::Saved(SavedMeeting {
            folder,
            title,
            summary,
            summary_error,
        }))
    }
}

/// 회의 중에 쌓이는 기록.
struct Record {
    folder: String,
    started_at: NaiveDateTime,
    /// 발화 번호와 회의록 한 줄. 발화가 들린 순서대로 쌓인다.
    entries: Vec<(u64, TranscriptEntry)>,
}

impl Record {
    /// 이벤트를 기록에 반영한다. 회의록에 쓸 내용이 바뀌었으면 `true`.
    fn note(&mut self, event: &InterpreterEvent) -> bool {
        match event {
            InterpreterEvent::Transcription(TranscriptionEvent::Heard(utterance)) => {
                let entry = TranscriptEntry {
                    spoken_at: self.started_at + whole_seconds(utterance.started_after),
                    origin: utterance.origin,
                    original: utterance.text.clone(),
                    translation: None,
                };
                self.entries.push((utterance.id, entry));
                true
            }
            InterpreterEvent::Translation(TranslationEvent::Finished { utterance_id, text }) => {
                match self.entries.iter_mut().find(|(id, _)| id == utterance_id) {
                    Some((_, entry)) => {
                        entry.translation = Some(text.clone());
                        true
                    }
                    None => false,
                }
            }
            // 번역 중간 과정과 실패는 화면에만 보이고 회의록에는 남기지 않는다.
            _ => false,
        }
    }

    fn save_transcript(&self, store: &dyn MeetingStore) -> Result<(), StoreError> {
        let markdown = transcript_markdown(self.started_at, &self.transcript_entries());
        store.write_file(&self.folder, TRANSCRIPT_FILE, &markdown)
    }

    /// 발화 번호를 뗀, 회의록에 적을 줄들.
    fn transcript_entries(&self) -> Vec<TranscriptEntry> {
        self.entries
            .iter()
            .map(|(_, entry)| entry.clone())
            .collect()
    }
}

/// 회의록의 시각은 초 단위로 적으므로 소수점 아래는 버린다.
fn whole_seconds(duration: Duration) -> chrono::Duration {
    chrono::Duration::seconds(duration.as_secs() as i64)
}

/// 잠금을 쥔 스레드가 패닉했더라도 기록 자체는 멀쩡하므로 그대로 쓴다.
fn lock(record: &Mutex<Record>) -> MutexGuard<'_, Record> {
    record
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{AudioChunk, AudioFormat};
    use crate::ports::{Language, Transcription};
    use crate::testing::{
        FakeAudioSource, FakeLlm, FakeTranscriber, FixedClock, LoudIsSpeech, MemoryStore,
    };

    const IN_PROGRESS: &str = "2026-12-17_1432_진행중";

    /// 1초 쉬고 1초 말하기를 `utterances`번 반복하는 소리. 첫 말은 14:32:01에 시작한다.
    fn audio(utterances: usize) -> Vec<(AudioOrigin, Box<dyn AudioSource>)> {
        let format = AudioFormat {
            sample_rate: 16_000,
            channels: 1,
        };
        let chunk = |value: f32| AudioChunk {
            format,
            samples: vec![value; 16_000],
        };
        let mut chunks: Vec<AudioChunk> = (0..utterances)
            .flat_map(|_| [chunk(0.0), chunk(1.0)])
            .collect();
        chunks.push(chunk(0.0));
        let source: Box<dyn AudioSource> = Box::new(FakeAudioSource::playing(chunks));
        vec![(AudioOrigin::SystemAudio, source)]
    }

    /// 가짜 부품으로 14:32:00에 회의를 시작한다.
    fn start_meeting(
        store: &MemoryStore,
        sources: Vec<(AudioOrigin, Box<dyn AudioSource>)>,
        transcriber: FakeTranscriber,
        translator: FakeLlm,
    ) -> LiveMeeting {
        let parts = MeetingParts {
            sources,
            new_detector: Box::new(|| Box::new(LoudIsSpeech)),
            transcriber: Box::new(transcriber),
            transcription_options: TranscriptionOptions {
                skip_microphone_echo: false,
            },
            translator: Box::new(translator),
            store: Arc::new(store.clone()),
            clock: Arc::new(FixedClock::at(14, 32, 0)),
        };
        LiveMeeting::start(parts, |_| {}).unwrap()
    }

    fn saved(outcome: MeetingOutcome) -> SavedMeeting {
        match outcome {
            MeetingOutcome::Saved(meeting) => meeting,
            MeetingOutcome::NothingSaid => panic!("저장된 회의가 있어야 한다"),
        }
    }

    #[test]
    fn a_whole_meeting_leaves_a_titled_folder_with_transcript_and_summary() {
        let store = MemoryStore::default();
        let meeting = start_meeting(
            &store,
            audio(2),
            FakeTranscriber::saying(&["Let's get started.", "We ship on Friday."]),
            FakeLlm::replying(&["시작하죠.", "금요일에 출시합니다."]),
        );
        let summarizer = FakeLlm::replying(&["제목: 출시 일정 회의\n\n금요일에 출시하기로 했다."]);

        let meeting = saved(meeting.finish(&summarizer, None).unwrap());

        let folder = "2026-12-17_1432_출시 일정 회의";
        assert_eq!(meeting.folder, folder);
        assert_eq!(meeting.title, "출시 일정 회의");
        assert_eq!(store.folder_names(), [folder]);
        assert_eq!(
            store.file(folder, "회의록.md").unwrap(),
            "# 회의록\n\
             \n\
             - 시작: 2026-12-17 14:32\n\
             \n\
             **[14:32:00] 상대** Let's get started.\n\
             > 시작하죠.\n\
             \n\
             **[14:32:02] 상대** We ship on Friday.\n\
             > 금요일에 출시합니다.\n"
        );
        assert_eq!(
            store.file(folder, "요약.md").unwrap(),
            "# 출시 일정 회의\n\n- 일시: 2026-12-17 14:32\n\n금요일에 출시하기로 했다.\n"
        );
        assert_eq!(meeting.summary, store.file(folder, "요약.md"));
        assert_eq!(meeting.summary_error, None);
    }

    #[test]
    fn the_transcript_is_on_disk_while_the_meeting_is_still_going() {
        let store = MemoryStore::default();

        // 가짜 오디오는 시작과 동시에 다 재생되지만, 받아쓰기는 다른 스레드에서 진행된다.
        // 회의를 끝내지 않고(요약 없이) 통역만 마무리해, 그 시점의 파일을 본다.
        let meeting = start_meeting(
            &store,
            audio(1),
            FakeTranscriber::saying(&["Let's get started."]),
            FakeLlm::replying(&["시작하죠."]),
        );
        meeting.interpreter.finish();

        assert_eq!(store.folder_names(), [IN_PROGRESS]);
        let transcript = store.file(IN_PROGRESS, "회의록.md").unwrap();
        assert!(transcript.contains("Let's get started."), "{transcript}");
        assert!(transcript.contains("> 시작하죠."), "{transcript}");
        assert_eq!(store.file(IN_PROGRESS, "요약.md"), None);
    }

    #[test]
    fn untranslated_speech_is_recorded_without_a_translation_line() {
        let store = MemoryStore::default();
        let korean = Ok(Transcription {
            text: "네, 알겠습니다.".into(),
            language: Language::Korean,
        });
        let meeting = start_meeting(
            &store,
            audio(1),
            FakeTranscriber::returning(vec![korean]),
            FakeLlm::replying(&[]),
        );

        let meeting = saved(
            meeting
                .finish(&FakeLlm::replying(&["제목: 짧은 확인\n확인했다."]), None)
                .unwrap(),
        );

        let transcript = store.file(&meeting.folder, "회의록.md").unwrap();
        assert!(transcript.ends_with("**[14:32:00] 상대** 네, 알겠습니다.\n"));
    }

    #[test]
    fn a_meeting_where_nothing_was_said_leaves_no_folder() {
        let store = MemoryStore::default();
        let meeting = start_meeting(
            &store,
            audio(0),
            FakeTranscriber::saying(&[]),
            FakeLlm::replying(&[]),
        );
        let summarizer_that_must_not_be_called = FakeLlm::replying(&[]);

        let outcome = meeting
            .finish(&summarizer_that_must_not_be_called, None)
            .unwrap();

        assert_eq!(outcome, MeetingOutcome::NothingSaid);
        assert_eq!(store.folder_names(), Vec::<String>::new());
    }

    #[test]
    fn if_the_summary_fails_the_transcript_is_still_kept() {
        let store = MemoryStore::default();
        let meeting = start_meeting(
            &store,
            audio(1),
            FakeTranscriber::saying(&["Let's get started."]),
            FakeLlm::replying(&["시작하죠."]),
        );
        let broken_summarizer = FakeLlm::returning(vec![Err(LlmError::MissingApiKey)]);

        let meeting = saved(meeting.finish(&broken_summarizer, None).unwrap());

        assert_eq!(meeting.folder, "2026-12-17_1432_회의");
        assert_eq!(meeting.summary, None);
        assert_eq!(meeting.summary_error, Some(LlmError::MissingApiKey));
        assert!(store.file(&meeting.folder, "회의록.md").is_some());
        assert_eq!(store.file(&meeting.folder, "요약.md"), None);
    }

    #[test]
    fn a_failed_translation_leaves_the_original_words_in_the_transcript() {
        let store = MemoryStore::default();
        let meeting = start_meeting(
            &store,
            audio(1),
            FakeTranscriber::saying(&["Let's get started."]),
            FakeLlm::returning(vec![Err(LlmError::Failed("연결 끊김".into()))]),
        );

        let meeting = saved(
            meeting
                .finish(&FakeLlm::replying(&["제목: 시작\n시작했다."]), None)
                .unwrap(),
        );

        let transcript = store.file(&meeting.folder, "회의록.md").unwrap();
        assert!(transcript.ends_with("**[14:32:00] 상대** Let's get started.\n"));
    }

    #[test]
    fn two_meetings_with_the_same_title_in_the_same_minute_do_not_collide() {
        let store = MemoryStore::default();
        let finish_one = || {
            let meeting = start_meeting(
                &store,
                audio(1),
                FakeTranscriber::saying(&["Stand-up."]),
                FakeLlm::replying(&["스탠드업."]),
            );
            saved(
                meeting
                    .finish(&FakeLlm::replying(&["제목: 스탠드업\n짧은 회의."]), None)
                    .unwrap(),
            )
            .folder
        };

        let first = finish_one();
        let second = finish_one();

        assert_eq!(first, "2026-12-17_1432_스탠드업");
        assert_eq!(second, "2026-12-17_1432_스탠드업 (2)");
    }

    #[test]
    fn if_audio_cannot_start_no_empty_folder_is_left_behind() {
        let store = MemoryStore::default();
        let broken: Box<dyn AudioSource> = Box::new(FakeAudioSource::failing(
            AudioError::DeviceNotFound("마이크".into()),
        ));
        let parts = MeetingParts {
            sources: vec![(AudioOrigin::Microphone, broken)],
            new_detector: Box::new(|| Box::new(LoudIsSpeech)),
            transcriber: Box::new(FakeTranscriber::saying(&[])),
            transcription_options: TranscriptionOptions {
                skip_microphone_echo: false,
            },
            translator: Box::new(FakeLlm::replying(&[])),
            store: Arc::new(store.clone()),
            clock: Arc::new(FixedClock::at(14, 32, 0)),
        };

        let result = LiveMeeting::start(parts, |_| {});

        assert_eq!(
            result.err(),
            Some(MeetingError::Audio(AudioError::DeviceNotFound(
                "마이크".into()
            )))
        );
        assert_eq!(store.folder_names(), Vec::<String>::new());
    }
}
