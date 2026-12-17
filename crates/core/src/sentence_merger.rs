//! 절 단위로 나간 자막을, 문장이 끝났을 때 한 문장으로 합친다.
//!
//! 말하는 도중에는 빨리 보여주는 것이 중요해서 절 단위로 끊어 번역한다. 하지만 조각마다
//! 따로 번역한 글은 어순이 어색하다(영어는 "결론 because 이유", 한국어는 "이유라서 결론").
//! 그래서 문장이 끝나면 조각들을 한 문장으로 합쳐, 문장 전체를 다시 번역할 수 있게 한다.
//!
//! 문장은 이럴 때 끝난 것으로 본다.
//! - 절이 문장부호(. ! ?)로 끝났을 때
//! - 말이 멈춰 발화가 끝났을 때(문장부호가 없어도)
//!
//! 절 하나로 된 문장은 합칠 것이 없다. 그 절의 번역이 곧 문장 전체의 번역이다.

use std::time::Duration;

use crate::clause_boundary::ends_sentence;
use crate::pipeline::Utterance;
use crate::ports::Language;

/// 합친 문장의 최대 길이(글자 수). 이보다 길면 자막 한 장으로 읽기 어려워 합치지 않는다.
const MAX_SENTENCE_CHARS: usize = 200;

/// 합치라는 지시: 이미 나간 절들을 한 문장으로 바꾼다.
#[derive(Debug, Clone, PartialEq)]
pub struct Merge {
    /// 이 문장으로 대체되는 절들의 번호.
    pub replaced_ids: Vec<u64>,
    /// 절들을 이은 문장 전체.
    pub text: String,
    pub language: Language,
    /// 문장의 첫 절이 시작된 때.
    pub started_after: Duration,
}

/// 소스 하나에서, 아직 끝나지 않은 문장의 절들을 모아 둔다.
#[derive(Default)]
pub struct SentenceMerger {
    open_sentence: Vec<Utterance>,
}

impl SentenceMerger {
    /// 절 하나가 확정됐다. 이 절로 문장이 끝났고 합칠 것이 있으면 돌려준다.
    pub fn clause_heard(&mut self, clause: &Utterance) -> Option<Merge> {
        self.open_sentence.push(clause.clone());
        if self.joined_len() > MAX_SENTENCE_CHARS {
            // 끝없이 이어지는 말은 합치기를 포기하고, 다음 절부터 새로 모은다.
            self.open_sentence.clear();
            return None;
        }
        let last_word = clause.text.split_whitespace().next_back().unwrap_or("");
        ends_sentence(last_word).then(|| self.close()).flatten()
    }

    /// 발화가 끝났다(말이 멈췄다). 문장부호가 없어도 문장이 끝난 것으로 본다.
    pub fn utterance_ended(&mut self) -> Option<Merge> {
        self.close()
    }

    fn close(&mut self) -> Option<Merge> {
        let clauses = std::mem::take(&mut self.open_sentence);
        let [first, .., last] = clauses.as_slice() else {
            // 절이 없거나 하나뿐이면 합칠 것이 없다.
            return None;
        };
        Some(Merge {
            replaced_ids: clauses.iter().map(|clause| clause.id).collect(),
            text: clauses
                .iter()
                .map(|clause| clause.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
            language: last.language,
            started_after: first.started_after,
        })
    }

    fn joined_len(&self) -> usize {
        let letters: usize = self
            .open_sentence
            .iter()
            .map(|clause| clause.text.chars().count())
            .sum();
        letters + self.open_sentence.len().saturating_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::AudioOrigin;

    fn clause(id: u64, text: &str) -> Utterance {
        Utterance {
            id,
            origin: AudioOrigin::SystemAudio,
            text: text.to_string(),
            language: Language::English,
            started_after: Duration::from_secs(id),
        }
    }

    #[test]
    fn clauses_are_merged_when_the_sentence_ends() {
        let mut merger = SentenceMerger::default();

        let after_first = merger.clause_heard(&clause(1, "We will ship on Friday"));
        let after_second = merger.clause_heard(&clause(2, "because the tests passed."));

        assert_eq!(after_first, None);
        assert_eq!(
            after_second,
            Some(Merge {
                replaced_ids: vec![1, 2],
                text: "We will ship on Friday because the tests passed.".into(),
                language: Language::English,
                started_after: Duration::from_secs(1),
            })
        );
    }

    #[test]
    fn a_sentence_that_came_out_as_one_clause_needs_no_merging() {
        let mut merger = SentenceMerger::default();

        assert_eq!(
            merger.clause_heard(&clause(1, "Good morning everyone.")),
            None
        );
        // 다음 문장은 새로 모은다.
        assert_eq!(merger.clause_heard(&clause(2, "Let's begin")), None);
        assert_eq!(
            merger
                .clause_heard(&clause(3, "with the schedule."))
                .unwrap()
                .replaced_ids,
            [2, 3]
        );
    }

    #[test]
    fn the_end_of_an_utterance_closes_the_sentence_even_without_punctuation() {
        let mut merger = SentenceMerger::default();
        merger.clause_heard(&clause(1, "We will ship on Friday"));
        merger.clause_heard(&clause(2, "because the tests passed"));

        let merge = merger.utterance_ended().unwrap();

        assert_eq!(
            merge.text,
            "We will ship on Friday because the tests passed"
        );
        assert_eq!(merger.utterance_ended(), None);
    }

    #[test]
    fn an_ellipsis_does_not_end_the_sentence() {
        let mut merger = SentenceMerger::default();

        assert_eq!(merger.clause_heard(&clause(1, "Well, I think...")), None);
        assert!(merger.clause_heard(&clause(2, "we should wait.")).is_some());
    }

    #[test]
    fn a_run_on_too_long_for_one_caption_is_left_as_separate_clauses() {
        let mut merger = SentenceMerger::default();
        let long_clause = "word ".repeat(24); // 약 120자

        merger.clause_heard(&clause(1, long_clause.trim()));
        let after_second = merger.clause_heard(&clause(2, &format!("{}.", long_clause.trim())));

        assert_eq!(after_second, None);
        // 포기한 뒤에는 처음부터 다시 모은다.
        assert_eq!(merger.clause_heard(&clause(3, "Short one")), None);
        assert_eq!(
            merger
                .clause_heard(&clause(4, "ends here."))
                .unwrap()
                .replaced_ids,
            [3, 4]
        );
    }
}
