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
use crate::pipeline::{TranscriptionEvent, TranscriptionOptions, Utterance};
use crate::ports::{
    AudioError, AudioSource, Clock, Llm, LlmError, MeetingStore, SpeechDetector, StoreError,
    Transcriber,
};
use crate::summarize::{SummaryOptions, UNTITLED, summarize};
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
    pub fn finish(
        self,
        summarizer: &dyn Llm,
        summary_options: SummaryOptions,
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
            match summarize(summarizer, &record.transcript_entries(), summary_options) {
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
            InterpreterEvent::Transcription(TranscriptionEvent::Merged {
                replaced_ids,
                sentence,
            }) => {
                self.merge(replaced_ids, sentence);
                true
            }
            // 번역 중간 과정과 실패는 화면에만 보이고 회의록에는 남기지 않는다.
            _ => false,
        }
    }

    /// 절 단위로 적어 둔 줄들을 한 문장의 줄로 바꾼다.
    ///
    /// 문장 전체의 번역은 조금 뒤에 온다. 그때까지는 절마다 해 둔 번역을 이어 붙여 둔다.
    fn merge(&mut self, replaced_ids: &[u64], sentence: &Utterance) {
        let is_replaced = |id: &u64| replaced_ids.contains(id);
        let Some(position) = self.entries.iter().position(|(id, _)| is_replaced(id)) else {
            return;
        };
        let translations_so_far: Vec<&str> = self
            .entries
            .iter()
            .filter(|(id, _)| is_replaced(id))
            .filter_map(|(_, entry)| entry.translation.as_deref())
            .collect();
        let merged = TranscriptEntry {
            spoken_at: self.started_at + whole_seconds(sentence.started_after),
            origin: sentence.origin,
            original: sentence.text.clone(),
            translation: (!translations_so_far.is_empty()).then(|| translations_so_far.join(" ")),
        };
        self.entries.retain(|(id, _)| !is_replaced(id));
        self.entries.insert(position, (sentence.id, merged));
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

    /// 1.5초 쉬고 1초 말하기를 `utterances`번 반복하는 소리.
    /// 첫 말은 14:32:01에, 다음 말은 14:32:03에 시작한다.
    fn audio(utterances: usize) -> Vec<(AudioOrigin, Box<dyn AudioSource>)> {
        let format = AudioFormat {
            sample_rate: 16_000,
            channels: 1,
        };
        let pause = || AudioChunk {
            format,
            samples: vec![0.0; 24_000],
        };
        let speech = || AudioChunk {
            format,
            samples: vec![1.0; 16_000],
        };
        let mut chunks: Vec<AudioChunk> =
            (0..utterances).flat_map(|_| [pause(), speech()]).collect();
        chunks.push(pause());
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
                interim_every: None,
                report_lag: false,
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

        let meeting = saved(
            meeting
                .finish(&summarizer, SummaryOptions::default())
                .unwrap(),
        );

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
             **[14:32:01] 상대** Let's get started.\n\
             > 시작하죠.\n\
             \n\
             **[14:32:03] 상대** We ship on Friday.\n\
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
                .finish(
                    &FakeLlm::replying(&["제목: 짧은 확인\n확인했다."]),
                    SummaryOptions::default(),
                )
                .unwrap(),
        );

        let transcript = store.file(&meeting.folder, "회의록.md").unwrap();
        assert!(transcript.ends_with("**[14:32:01] 상대** 네, 알겠습니다.\n"));
    }

    #[test]
    fn a_sentence_heard_in_pieces_is_recorded_as_one_line_with_its_whole_translation() {
        use std::time::Duration;

        let mut record = Record {
            folder: IN_PROGRESS.into(),
            started_at: FixedClock::at(14, 32, 0).0,
            entries: Vec::new(),
        };
        let utterance = |id: u64, text: &str, seconds: u64| Utterance {
            id,
            origin: AudioOrigin::SystemAudio,
            text: text.into(),
            language: Language::English,
            started_after: Duration::from_secs(seconds),
        };
        let heard = |utterance: Utterance| {
            InterpreterEvent::Transcription(TranscriptionEvent::Heard(utterance))
        };
        let translated = |utterance_id: u64, text: &str| {
            InterpreterEvent::Translation(TranslationEvent::Finished {
                utterance_id,
                text: text.into(),
            })
        };
        let lines = |record: &Record| -> Vec<(String, Option<String>)> {
            record
                .transcript_entries()
                .into_iter()
                .map(|entry| (entry.original, entry.translation))
                .collect()
        };

        // 절 두 개가 따로 들리고 따로 번역된다.
        record.note(&heard(utterance(1, "We ship on Friday", 5)));
        record.note(&translated(1, "금요일에 출시합니다"));
        record.note(&heard(utterance(2, "because the tests passed.", 7)));
        record.note(&translated(2, "테스트가 통과했기 때문에."));
        // 문장이 끝나 한 문장으로 합쳐진다.
        record.note(&InterpreterEvent::Transcription(
            TranscriptionEvent::Merged {
                replaced_ids: vec![1, 2],
                sentence: utterance(3, "We ship on Friday because the tests passed.", 5),
            },
        ));

        // 문장 전체의 번역이 오기 전: 조각 번역을 이어 붙여 둔다.
        assert_eq!(
            lines(&record),
            [(
                "We ship on Friday because the tests passed.".to_string(),
                Some("금요일에 출시합니다 테스트가 통과했기 때문에.".to_string())
            )]
        );

        // 문장 전체의 번역이 오면 그것으로 바꾼다.
        record.note(&translated(3, "테스트가 통과해서 금요일에 출시합니다."));
        assert_eq!(
            lines(&record),
            [(
                "We ship on Friday because the tests passed.".to_string(),
                Some("테스트가 통과해서 금요일에 출시합니다.".to_string())
            )]
        );
        assert_eq!(
            record.transcript_entries()[0].spoken_at,
            FixedClock::at(14, 32, 5).0
        );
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
            .finish(
                &summarizer_that_must_not_be_called,
                SummaryOptions::default(),
            )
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

        let meeting = saved(
            meeting
                .finish(&broken_summarizer, SummaryOptions::default())
                .unwrap(),
        );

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
                .finish(
                    &FakeLlm::replying(&["제목: 시작\n시작했다."]),
                    SummaryOptions::default(),
                )
                .unwrap(),
        );

        let transcript = store.file(&meeting.folder, "회의록.md").unwrap();
        assert!(transcript.ends_with("**[14:32:01] 상대** Let's get started.\n"));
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
                    .finish(
                        &FakeLlm::replying(&["제목: 스탠드업\n짧은 회의."]),
                        SummaryOptions::default(),
                    )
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
                interim_every: None,
                report_lag: false,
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
