//! 받아쓴 영어 발화를 한국어로 번역한다.
//!
//! 번역은 언어 모델(`Llm`)에 맡긴다. 여기서 하는 일은 두 가지다.
//! 1. 모델에게 보낼 요청을 만든다. 직전 발화 몇 개를 문맥으로 함께 보내, 대명사나 용어가
//!    앞뒤 문장과 어긋나지 않게 한다.
//! 2. 번역 요청을 줄 세워 하나씩 처리한다. 번역은 받아쓰기와 별개의 스레드에서 돌기 때문에,
//!    번역이 느려도 받아쓰기는 밀리지 않는다.

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use crate::pipeline::Utterance;
use crate::ports::{Effort, Language, Llm, LlmError, LlmRequest};

/// 문맥으로 함께 보낼 직전 발화 수.
const CONTEXT_LINES: usize = 4;

const INSTRUCTIONS: &str = "\
You translate live meeting captions from English into Korean. The translation is shown \
as subtitles while the meeting is still going on, so someone will read each line in a \
second or two.

The captions come from automatic speech recognition. They may contain misheard words or \
break off mid-sentence. Translate what the speaker most plausibly meant, in natural spoken \
Korean using polite speech (존댓말). Keep names, product names, and technical terms the \
way Korean colleagues would actually say them at work.

You get the conversation so far as pairs of lines, \"EN:\" for what was said and \"KO:\" for \
its translation, ending with one \"EN:\" line that has no translation yet. Use the earlier \
pairs only to stay consistent in terminology and to resolve what pronouns refer to.

Reply with the Korean translation of that last line and nothing else: no \"KO:\" label, \
no quotation marks, no notes.";

/// 모델이 번역 앞에 붙이곤 하는 라벨. 지침에서 붙이지 말라고 해도 작은 모델은 종종 붙인다.
const TRANSLATION_LABEL: &str = "KO:";

/// 영어 발화만 번역한다. 한국어는 번역할 필요가 없고, 그 밖의 언어는 대상이 아니다.
pub fn needs_translation(utterance: &Utterance) -> bool {
    utterance.language == Language::English
}

/// 이미 번역한 발화. 다음 번역의 문맥으로 쓴다.
#[derive(Debug, Clone, PartialEq)]
pub struct TranslatedLine {
    pub original: String,
    pub translation: String,
}

/// `text`를 번역해 달라는 요청을 만든다. `previous`는 직전 발화들(오래된 것부터)이다.
///
/// 모델에게는 이런 모양으로 보낸다. 마지막 `KO:` 뒤를 채우는 것이 모델의 일이다.
/// ```text
/// EN: Let's talk about Falcon.
/// KO: Falcon에 대해 이야기하죠.
/// EN: It ships on Friday.
/// KO:
/// ```
pub fn translation_request(previous: &[TranslatedLine], text: &str) -> LlmRequest {
    let mut input = String::new();
    for line in previous {
        input.push_str(&format!(
            "EN: {}\n{TRANSLATION_LABEL} {}\n",
            line.original, line.translation
        ));
    }
    input.push_str(&format!("EN: {text}\n{TRANSLATION_LABEL}"));

    LlmRequest {
        instructions: INSTRUCTIONS.to_string(),
        input,
        effort: Effort::Quick,
    }
}

/// 모델의 답에서 번역만 남긴다. 앞뒤 공백과, 혹시 붙여 온 라벨을 걷어낸다.
fn translation_only(reply: &str) -> &str {
    let reply = reply.trim();
    reply
        .strip_prefix(TRANSLATION_LABEL)
        .map_or(reply, str::trim_start)
}

#[derive(Debug, Clone, PartialEq)]
pub enum TranslationEvent {
    /// 번역이 만들어지는 중. `text_so_far`는 지금까지 나온 번역 전체다.
    Progress {
        utterance_id: u64,
        text_so_far: String,
    },
    Finished {
        utterance_id: u64,
        text: String,
    },
    /// 이 발화는 번역하지 못했다. 다음 발화의 번역은 계속된다.
    Failed {
        utterance_id: u64,
        error: LlmError,
    },
}

/// 진행 중인 실시간 번역.
pub struct LiveTranslation {
    queue: TranslationQueue,
    worker: JoinHandle<()>,
}

/// 번역할 발화를 줄 세우는 입구. 복제해서 여러 곳에서 쓸 수 있다.
#[derive(Clone)]
pub struct TranslationQueue {
    sender: Sender<Job>,
}

struct Job {
    utterance_id: u64,
    text: String,
}

impl TranslationQueue {
    /// 발화를 번역 대기열에 넣고 곧바로 돌아온다. 결과는 이벤트로 나온다.
    pub fn translate(&self, utterance: &Utterance) {
        // 번역이 이미 끝났다면 받을 곳이 없다. 버려도 된다.
        let _ = self.sender.send(Job {
            utterance_id: utterance.id,
            text: utterance.text.clone(),
        });
    }
}

impl LiveTranslation {
    /// 번역 스레드를 시작한다. 번역 진행과 결과마다 `on_event`가 그 스레드에서 불린다.
    pub fn start(
        llm: Box<dyn Llm>,
        on_event: impl FnMut(TranslationEvent) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (sender, jobs) = mpsc::channel();
        let worker = Worker {
            llm,
            on_event: Box::new(on_event),
            recent_lines: VecDeque::new(),
        };
        let worker = thread::Builder::new()
            .name("translation".into())
            .spawn(move || worker.run(jobs))?;
        Ok(Self {
            queue: TranslationQueue { sender },
            worker,
        })
    }

    pub fn queue(&self) -> TranslationQueue {
        self.queue.clone()
    }

    /// 대기열에 남은 발화를 모두 번역한 뒤 돌아온다.
    ///
    /// `queue()`로 받아 간 입구가 다른 곳에 남아 있으면 끝나지 않으므로, 먼저 모두 버려야 한다.
    pub fn finish(self) {
        drop(self.queue);
        // 번역 스레드가 패닉했더라도 여기서 할 수 있는 일은 없다.
        let _ = self.worker.join();
    }
}

struct Worker {
    llm: Box<dyn Llm>,
    on_event: Box<dyn FnMut(TranslationEvent) + Send>,
    recent_lines: VecDeque<TranslatedLine>,
}

impl Worker {
    fn run(mut self, jobs: Receiver<Job>) {
        // 입구가 모두 버려져 채널이 닫히면 반복이 끝난다.
        for job in jobs {
            self.translate(job);
        }
    }

    fn translate(&mut self, job: Job) {
        let utterance_id = job.utterance_id;
        let request = translation_request(self.recent_lines.make_contiguous(), &job.text);

        let mut text_so_far = String::new();
        let on_event = &mut self.on_event;
        let result = self.llm.complete(&request, &mut |piece| {
            text_so_far.push_str(piece);
            on_event(TranslationEvent::Progress {
                utterance_id,
                text_so_far: translation_only(&text_so_far).to_string(),
            });
        });

        match result {
            Ok(translation) => {
                let translation = translation_only(&translation).to_string();
                self.remember(TranslatedLine {
                    original: job.text,
                    translation: translation.clone(),
                });
                (self.on_event)(TranslationEvent::Finished {
                    utterance_id,
                    text: translation,
                });
            }
            Err(error) => (self.on_event)(TranslationEvent::Failed {
                utterance_id,
                error,
            }),
        }
    }

    fn remember(&mut self, line: TranslatedLine) {
        self.recent_lines.push_back(line);
        if self.recent_lines.len() > CONTEXT_LINES {
            self.recent_lines.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::*;
    use crate::audio::AudioOrigin;
    use crate::testing::FakeLlm;

    fn utterance(id: u64, text: &str, language: Language) -> Utterance {
        Utterance {
            id,
            origin: AudioOrigin::SystemAudio,
            text: text.to_string(),
            language,
            started_after: Duration::ZERO,
        }
    }

    /// 발화들을 차례로 번역시키고, 나온 이벤트를 순서대로 돌려준다.
    fn translate_all(llm: FakeLlm, texts: &[&str]) -> Vec<TranslationEvent> {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let translation =
            LiveTranslation::start(Box::new(llm), move |event| sink.lock().unwrap().push(event))
                .unwrap();
        let queue = translation.queue();
        for (index, text) in texts.iter().enumerate() {
            queue.translate(&utterance(index as u64 + 1, text, Language::English));
        }
        drop(queue);
        translation.finish();
        events.lock().unwrap().clone()
    }

    fn finished(events: &[TranslationEvent]) -> Vec<(u64, &str)> {
        events
            .iter()
            .filter_map(|event| match event {
                TranslationEvent::Finished { utterance_id, text } => {
                    Some((*utterance_id, text.as_str()))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn only_english_utterances_need_translation() {
        assert!(needs_translation(&utterance(
            1,
            "Hello.",
            Language::English
        )));
        assert!(!needs_translation(&utterance(
            2,
            "안녕하세요.",
            Language::Korean
        )));
        assert!(!needs_translation(&utterance(
            3,
            "こんにちは。",
            Language::Other("ja".into())
        )));
    }

    #[test]
    fn the_first_request_contains_just_the_line() {
        let request = translation_request(&[], "Let's get started.");

        assert_eq!(request.input, "EN: Let's get started.\nKO:");
        assert_eq!(request.effort, Effort::Quick);
    }

    #[test]
    fn later_requests_carry_the_previous_lines_as_context() {
        let previous = [TranslatedLine {
            original: "Let's talk about Falcon.".into(),
            translation: "Falcon에 대해 이야기하죠.".into(),
        }];

        let request = translation_request(&previous, "It ships on Friday.");

        assert_eq!(
            request.input,
            "EN: Let's talk about Falcon.\n\
             KO: Falcon에 대해 이야기하죠.\n\
             EN: It ships on Friday.\n\
             KO:"
        );
    }

    #[test]
    fn a_label_the_model_adds_anyway_is_removed() {
        let events = translate_all(FakeLlm::replying(&["KO: 시작하죠."]), &["Let's start."]);

        assert_eq!(finished(&events), [(1, "시작하죠.")]);
        // 번역이 만들어지는 중에도 라벨은 보이지 않는다.
        for event in &events {
            if let TranslationEvent::Progress { text_so_far, .. } = event {
                assert!(!text_so_far.contains("KO"), "{text_so_far}");
            }
        }
    }

    #[test]
    fn a_translation_streams_in_and_then_finishes() {
        let events = translate_all(FakeLlm::replying(&["시작하죠."]), &["Let's get started."]);

        assert_eq!(
            events,
            [
                TranslationEvent::Progress {
                    utterance_id: 1,
                    text_so_far: "시작".into()
                },
                TranslationEvent::Progress {
                    utterance_id: 1,
                    text_so_far: "시작하죠.".into()
                },
                TranslationEvent::Finished {
                    utterance_id: 1,
                    text: "시작하죠.".into()
                },
            ]
        );
    }

    #[test]
    fn utterances_are_translated_in_order_each_seeing_the_ones_before() {
        let llm = FakeLlm::replying(&["Falcon에 대해 이야기하죠.", "금요일에 출시됩니다."]);
        let requests = llm.requests();

        let events = translate_all(llm, &["Let's talk about Falcon.", "It ships on Friday."]);

        assert_eq!(
            finished(&events),
            [
                (1, "Falcon에 대해 이야기하죠."),
                (2, "금요일에 출시됩니다.")
            ]
        );
        let requests = requests.lock().unwrap();
        assert_eq!(requests[0].input, "EN: Let's talk about Falcon.\nKO:");
        assert!(requests[1].input.contains("EN: Let's talk about Falcon."));
        assert!(requests[1].input.contains("KO: Falcon에 대해 이야기하죠."));
    }

    #[test]
    fn only_the_most_recent_lines_are_kept_as_context() {
        let texts = ["One.", "Two.", "Three.", "Four.", "Five.", "Six."];
        let llm = FakeLlm::replying(&["하나.", "둘.", "셋.", "넷.", "다섯.", "여섯."]);
        let requests = llm.requests();

        translate_all(llm, &texts);

        let last_request = &requests.lock().unwrap()[5].input;
        assert!(!last_request.contains("EN: One."));
        assert!(last_request.contains("EN: Two."));
        assert!(last_request.contains("EN: Five."));
    }

    #[test]
    fn a_failed_translation_is_reported_and_left_out_of_the_context() {
        let llm = FakeLlm::returning(vec![
            Err(LlmError::Failed("연결 끊김".into())),
            Ok("다시 연결됐습니다.".into()),
        ]);
        let requests = llm.requests();

        let events = translate_all(llm, &["Can you hear me?", "We're back."]);

        assert_eq!(
            events[0],
            TranslationEvent::Failed {
                utterance_id: 1,
                error: LlmError::Failed("연결 끊김".into())
            }
        );
        assert_eq!(finished(&events), [(2, "다시 연결됐습니다.")]);
        // 번역에 실패한 발화는 문맥에 넣지 않는다.
        assert_eq!(requests.lock().unwrap()[1].input, "EN: We're back.\nKO:");
    }

    #[test]
    fn surrounding_whitespace_from_the_model_is_trimmed() {
        let events = translate_all(FakeLlm::replying(&["\n시작하죠.\n"]), &["Let's start."]);

        assert_eq!(finished(&events), [(1, "시작하죠.")]);
    }
}
