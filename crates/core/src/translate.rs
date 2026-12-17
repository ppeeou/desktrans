//! 받아쓴 영어 발화를 한국어로 번역한다.
//!
//! 번역은 언어 모델(`Llm`)에 맡긴다. 여기서 하는 일은 두 가지다.
//! 1. 모델에게 보낼 요청을 만든다. 직전 발화 몇 개를 문맥으로 함께 보내, 대명사나 용어를
//!    앞뒤 말에 맞게 옮길 수 있게 한다.
//! 2. 번역 요청을 줄 세워 하나씩 처리한다. 번역은 받아쓰기와 별개의 스레드에서 돌기 때문에,
//!    번역이 느려도 받아쓰기는 밀리지 않는다.
//!
//! 문맥으로는 직전 발화의 **원문만** 보낸다. 번역까지 함께 보내면 작은 모델은 새 줄을
//! 번역하는 대신 앞 줄의 번역을 베껴 쓰고, 한 번 잘못된 번역이 그 뒤의 번역 전부로 번진다
//! (실제로 겪은 문제다). 원문만 보내면 베낄 번역이 없고, 번역끼리 서로 영향을 주지 않는다.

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

Each request gives you one line to translate. It may also give you the few lines that were \
said just before it. Those earlier lines are there only so you can tell what pronouns and \
half-finished phrases refer to; they have already been translated and shown, so leave them \
out of your answer.

Reply with the Korean translation of the one line to translate and nothing else: no labels, \
no quotation marks, no notes.";

const CONTEXT_HEADING: &str = "Said just before (context only, do not translate):";
const LINE_HEADING: &str = "Translate this line:";

/// 영어 발화만 번역한다. 한국어 발화는 번역할 필요가 없다.
pub fn needs_translation(utterance: &Utterance) -> bool {
    utterance.language == Language::English
}

/// `text`를 번역해 달라는 요청을 만든다. `said_before`는 직전 발화들의 원문(오래된 것부터)이다.
///
/// 모델에게는 이런 모양으로 보낸다.
/// ```text
/// Said just before (context only, do not translate):
/// Let's talk about Falcon.
///
/// Translate this line:
/// It ships on Friday.
/// ```
pub fn translation_request(said_before: &[String], text: &str) -> LlmRequest {
    let mut input = String::new();
    if !said_before.is_empty() {
        input.push_str(&format!(
            "{CONTEXT_HEADING}\n{}\n\n",
            said_before.join("\n")
        ));
    }
    input.push_str(&format!("{LINE_HEADING}\n{text}"));

    LlmRequest {
        instructions: INSTRUCTIONS.to_string(),
        input,
        effort: Effort::Quick,
    }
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
    /// 이 발화가 대신하는 절들의 번호. 절들을 합친 문장을 다시 번역할 때만 있다.
    replaces: Vec<u64>,
}

impl TranslationQueue {
    /// 발화를 번역 대기열에 넣고 곧바로 돌아온다. 결과는 이벤트로 나온다.
    pub fn translate(&self, utterance: &Utterance) {
        self.enqueue(utterance, Vec::new());
    }

    /// 절들을 합친 문장을 통째로 다시 번역해 달라고 대기열에 넣는다.
    ///
    /// 절마다 따로 한 번역(`replaced_ids`)은 문맥에서 빼고 번역한다. 이 번역은 화면에 이미
    /// 보이는 번역을 대신하므로, 만들어지는 중간 과정은 알리지 않고 완성된 뒤에만 알린다.
    pub fn retranslate_as_one(&self, sentence: &Utterance, replaced_ids: &[u64]) {
        self.enqueue(sentence, replaced_ids.to_vec());
    }

    fn enqueue(&self, utterance: &Utterance, replaces: Vec<u64>) {
        // 번역이 이미 끝났다면 받을 곳이 없다. 버려도 된다.
        let _ = self.sender.send(Job {
            utterance_id: utterance.id,
            text: utterance.text.clone(),
            replaces,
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
    /// 최근에 번역을 맡은 발화들의 원문과 그 번호. 다음 번역의 문맥으로 쓴다.
    recent_lines: VecDeque<(u64, String)>,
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
        let replaces_shown_translation = !job.replaces.is_empty();
        // 합친 문장을 번역할 때, 그 문장의 조각들은 문맥이 아니라 번역 대상 자신이다.
        self.recent_lines
            .retain(|(id, _)| !job.replaces.contains(id));
        let said_before: Vec<String> = self
            .recent_lines
            .iter()
            .map(|(_, original)| original.clone())
            .collect();
        let request = translation_request(&said_before, &job.text);
        self.remember(utterance_id, job.text);

        let mut text_so_far = String::new();
        let on_event = &mut self.on_event;
        let result = self.llm.complete(&request, &mut |piece| {
            text_so_far.push_str(piece);
            // 이미 보이는 번역을 대신하는 경우, 반쯤 만들어진 글로 바꾸면 오히려 뒤로 간다.
            if !replaces_shown_translation {
                on_event(TranslationEvent::Progress {
                    utterance_id,
                    text_so_far: text_so_far.trim().to_string(),
                });
            }
        });

        (self.on_event)(match result {
            Ok(translation) => TranslationEvent::Finished {
                utterance_id,
                text: translation.trim().to_string(),
            },
            Err(error) => TranslationEvent::Failed {
                utterance_id,
                error,
            },
        });
    }

    /// 이 발화를 다음 번역들의 문맥으로 기억해 둔다. 번역이 실패하더라도 한 말은 한 말이다.
    fn remember(&mut self, utterance_id: u64, original: String) {
        self.recent_lines.push_back((utterance_id, original));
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
    }

    #[test]
    fn the_first_request_contains_just_the_line() {
        let request = translation_request(&[], "Let's get started.");

        assert_eq!(request.input, "Translate this line:\nLet's get started.");
        assert_eq!(request.effort, Effort::Quick);
    }

    #[test]
    fn later_requests_carry_what_was_said_before_but_not_its_translation() {
        let said_before = ["Let's talk about Falcon.".to_string()];

        let request = translation_request(&said_before, "It ships on Friday.");

        assert_eq!(
            request.input,
            "Said just before (context only, do not translate):\n\
             Let's talk about Falcon.\n\
             \n\
             Translate this line:\n\
             It ships on Friday."
        );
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
    fn utterances_are_translated_in_order_each_seeing_what_was_said_before() {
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
        assert_eq!(
            requests[0].input,
            "Translate this line:\nLet's talk about Falcon."
        );
        assert!(
            requests[1]
                .input
                .contains("Let's talk about Falcon.\n\nTranslate this line:")
        );
    }

    #[test]
    fn an_earlier_translation_never_appears_in_a_later_request() {
        // 번역을 문맥에 넣으면, 한 번 잘못된 번역이 그 뒤의 번역으로 계속 번진다.
        let llm = FakeLlm::replying(&["엉뚱한 번역", "두 번째 번역"]);
        let requests = llm.requests();

        translate_all(llm, &["Lord", "Let me introduce myself"]);

        assert!(!requests.lock().unwrap()[1].input.contains("엉뚱한 번역"));
    }

    #[test]
    fn only_the_most_recent_lines_are_kept_as_context() {
        let texts = ["One.", "Two.", "Three.", "Four.", "Five.", "Six."];
        let llm = FakeLlm::replying(&["하나.", "둘.", "셋.", "넷.", "다섯.", "여섯."]);
        let requests = llm.requests();

        translate_all(llm, &texts);

        let last_request = &requests.lock().unwrap()[5].input;
        assert!(!last_request.contains("One."));
        assert!(last_request.contains("Two.\nThree.\nFour.\nFive.\n\nTranslate this line:\nSix."));
    }

    #[test]
    fn a_failed_translation_is_reported_and_the_next_line_is_still_translated() {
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
        // 번역은 실패했어도 그 말을 한 것은 사실이므로, 다음 줄의 문맥에는 들어간다.
        assert!(
            requests.lock().unwrap()[1]
                .input
                .contains("Can you hear me?")
        );
    }

    #[test]
    fn a_merged_sentence_is_translated_whole_without_its_own_pieces_as_context() {
        let llm = FakeLlm::replying(&[
            "안녕하세요.",
            "금요일에 출시합니다",
            "테스트가 통과했기 때문에",
            "테스트가 모두 통과해서 금요일에 출시합니다.",
            "질문 있나요?",
        ]);
        let requests = llm.requests();
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let translation =
            LiveTranslation::start(Box::new(llm), move |event| sink.lock().unwrap().push(event))
                .unwrap();
        let queue = translation.queue();

        queue.translate(&utterance(1, "Hello.", Language::English));
        queue.translate(&utterance(2, "We ship on Friday", Language::English));
        queue.translate(&utterance(
            3,
            "because the tests passed.",
            Language::English,
        ));
        let sentence = utterance(
            4,
            "We ship on Friday because the tests passed.",
            Language::English,
        );
        queue.retranslate_as_one(&sentence, &[2, 3]);
        queue.translate(&utterance(5, "Any questions?", Language::English));
        drop(queue);
        translation.finish();

        let requests = requests.lock().unwrap();
        // 문장 전체를 번역할 때: 앞 문장은 문맥으로 쓰고, 자기 조각들은 문맥에서 뺀다.
        assert_eq!(
            requests[3].input,
            "Said just before (context only, do not translate):\n\
             Hello.\n\
             \n\
             Translate this line:\n\
             We ship on Friday because the tests passed."
        );
        // 그 뒤의 번역은 조각이 아니라 합친 문장을 문맥으로 본다.
        assert_eq!(
            requests[4].input,
            "Said just before (context only, do not translate):\n\
             Hello.\n\
             We ship on Friday because the tests passed.\n\
             \n\
             Translate this line:\n\
             Any questions?"
        );
        // 합친 문장의 번역은 중간 과정 없이 완성본만 알린다.
        let events = events.lock().unwrap();
        let about_sentence: Vec<&TranslationEvent> = events
            .iter()
            .filter(|event| {
                matches!(
                    event,
                    TranslationEvent::Progress {
                        utterance_id: 4,
                        ..
                    } | TranslationEvent::Finished {
                        utterance_id: 4,
                        ..
                    }
                )
            })
            .collect();
        assert_eq!(
            about_sentence,
            [&TranslationEvent::Finished {
                utterance_id: 4,
                text: "테스트가 모두 통과해서 금요일에 출시합니다.".into()
            }]
        );
    }

    #[test]
    fn surrounding_whitespace_from_the_model_is_trimmed() {
        let events = translate_all(FakeLlm::replying(&["\n시작하죠.\n"]), &["Let's start."]);

        assert_eq!(finished(&events), [(1, "시작하죠.")]);
    }
}
