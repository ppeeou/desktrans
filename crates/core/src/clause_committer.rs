//! 말하는 동안 계속 바뀌는 받아쓰기에서, 확정할 수 있는 절을 앞에서부터 떼어 낸다.
//!
//! 말이 이어지는 동안 받아쓰기는 지금까지의 소리 전체를 약 1초마다 다시 받아쓴다. 그래서
//! 들어오는 글은 매번 조금 더 길고, 끝부분은 앞서와 다를 수 있다.
//!
//! ```text
//! 1초: "Good morning."
//! 2초: "Good morning everyone. Let's"
//! 3초: "Good morning everyone. Let's get started with"   → "Good morning everyone." 확정
//! 4초: "Good morning everyone. Let's get started with the weekly meeting."
//! ```
//!
//! 규칙:
//! 1. **확정한 것은 고치지 않는다.** 확정한 절은 곧바로 번역되어 자막과 회의록에 들어간다.
//! 2. **확실할 때만 확정한다.** 절 경계(`clause_boundary`)가 있고, 그 앞부분이 직전 받아쓰기와
//!    같아야 한다. 두 번 연속 같게 받아써진 부분은 더 바뀌지 않는다고 본다.
//! 3. **너무 오래 기다리지 않는다.** 확정 못 한 말이 6초를 넘기면 경계가 없어도 끊는다.
//! 4. **말이 끝나면 남은 것을 모두 확정한다.**
//!
//! 확정하지 못한 나머지는 "아직 바뀔 수 있는 글"로 화면에 흐리게 보여준다.

use crate::audio::mono16k::TARGET_SAMPLE_RATE;
use crate::clause_boundary::{bare, clause_cut, forced_cut, joined_len};

/// 확정 못 한 말이 이만큼 쌓이면 경계가 없어도 끊는다(소리 길이 기준).
///
/// 6초는 영어로 열다섯 낱말, 85자쯤이다. 회화의 문장은 대개 이 안에 끝나므로, 여기까지
/// 경계가 없었다면 유난히 긴 문장이거나 받아쓰기가 문장부호를 놓친 것이다. 더 짧게 잡으면
/// 멀쩡한 문장이 한가운데서 끊기고, 더 길게 잡으면 자막이 너무 늦게 나온다.
const FORCE_AFTER_SAMPLES: u64 = 6 * TARGET_SAMPLE_RATE as u64;

/// 절 하나의 최대 길이(글자 수). 자막 한 줄로 읽을 수 있는 길이를 넘지 않게 한다.
const MAX_CLAUSE_CHARS: usize = 120;

/// 다시 받아쓴 글에서 "이미 확정한 부분의 끝"을 찾을 때, 낱말 수가 이만큼까지 달라졌어도 찾는다.
const ALIGNMENT_SLACK_WORDS: usize = 3;

/// 확정된 절.
#[derive(Debug, Clone, PartialEq)]
pub struct Clause {
    pub text: String,
    /// 이 절이 발화의 어디쯤에서 시작됐는지(발화 시작부터 센 샘플 수, 어림값).
    pub started_at_sample: u64,
}

/// 중간 받아쓰기를 처리한 결과.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Progress {
    /// 이번에 새로 확정된 절들.
    pub clauses: Vec<Clause>,
    /// 아직 확정하지 못한 나머지. 다음 받아쓰기에서 바뀔 수 있다.
    pub pending: String,
}

/// 발화 하나 동안의 확정 상태. 발화가 끝나면(`finish`) 처음 상태로 돌아간다.
#[derive(Default)]
pub struct ClauseCommitter {
    /// 이미 확정한 낱말들.
    committed: Vec<String>,
    /// 직전 받아쓰기에서 확정하지 못하고 남았던 낱말들.
    previous_pending: Vec<String>,
    /// 지금 확정을 기다리는 절이 시작된 위치(발화 시작부터 센 샘플 수).
    clause_started_at: u64,
}

impl ClauseCommitter {
    /// 말하는 도중의 받아쓰기를 받는다.
    ///
    /// `heard_samples`는 발화 시작부터 지금까지 들은 소리의 길이다.
    pub fn interim(&mut self, transcript: &str, heard_samples: u64) -> Progress {
        let words = split_words(without_cut_off_mark(transcript));
        let mut pending = self.words_after_committed(&words).to_vec();
        let mut clauses = Vec::new();

        while let Some(cut) = self.next_cut(&pending, heard_samples) {
            let cut = within_max_length(&pending, cut);
            clauses.push(self.commit(&pending[..cut], heard_samples));
            pending.drain(..cut);
        }

        self.previous_pending = pending.clone();
        Progress {
            clauses,
            pending: pending.join(" "),
        }
    }

    /// 발화가 끝났을 때의 최종 받아쓰기를 받는다. 남은 말을 모두 확정하고 처음 상태로 돌아간다.
    pub fn finish(&mut self, transcript: &str, heard_samples: u64) -> Vec<Clause> {
        let words = split_words(transcript);
        let mut pending = self.words_after_committed(&words).to_vec();
        let mut clauses = Vec::new();

        while !pending.is_empty() {
            let cut = within_max_length(&pending, pending.len());
            clauses.push(self.commit(&pending[..cut], heard_samples));
            pending.drain(..cut);
        }

        *self = Self::default();
        clauses
    }

    /// 확정하지 못한 채 남아 있는 말이 있는지.
    pub fn has_pending(&self) -> bool {
        !self.previous_pending.is_empty()
    }

    /// 지금 끊을 자리를 정한다. 끊을 것이 없으면 `None`.
    fn next_cut(&self, pending: &[String], heard_samples: u64) -> Option<usize> {
        if pending.is_empty() {
            return None;
        }
        let stable_words = self.words_agreeing_with_previous(pending);
        if let Some(cut) = clause_cut(pending, stable_words) {
            return Some(cut);
        }
        let waited = heard_samples.saturating_sub(self.clause_started_at);
        (waited > FORCE_AFTER_SAMPLES).then(|| forced_cut(pending))
    }

    /// 앞에서부터 몇 낱말이 직전 받아쓰기와 같은지.
    fn words_agreeing_with_previous(&self, pending: &[String]) -> usize {
        pending
            .iter()
            .zip(&self.previous_pending)
            .take_while(|(now, before)| bare(now) == bare(before))
            .count()
    }

    fn commit(&mut self, words: &[String], heard_samples: u64) -> Clause {
        let clause = Clause {
            text: words.join(" "),
            started_at_sample: self.clause_started_at,
        };
        self.committed.extend_from_slice(words);
        // 직전 받아쓰기의 남은 낱말도 같은 만큼 앞으로 당겨, 다음 비교의 자리가 맞게 한다.
        self.previous_pending
            .drain(..words.len().min(self.previous_pending.len()));
        // 다음 절은 대략 지금 들은 곳 근처에서 시작한다.
        self.clause_started_at = heard_samples;
        clause
    }

    /// 다시 받아쓴 글에서, 이미 확정한 부분 뒤의 낱말들을 돌려준다.
    ///
    /// 다시 받아쓰면 앞부분의 낱말 수가 조금 달라질 수 있다("10" ↔ "ten", 낱말 하나가 둘로).
    /// 그래서 낱말 수만 믿지 않고, 마지막으로 확정한 낱말이 다시 나오는 자리를 근처에서 찾는다.
    fn words_after_committed<'a>(&self, words: &'a [String]) -> &'a [String] {
        let Some(last_committed) = self.committed.last() else {
            return words;
        };
        let expected = self.committed.len();
        let nearest_first = (0..=ALIGNMENT_SLACK_WORDS)
            .flat_map(|distance| [expected.checked_sub(distance), Some(expected + distance)])
            .flatten();
        for end in nearest_first {
            if end >= 1 && end <= words.len() && bare(&words[end - 1]) == bare(last_committed) {
                return &words[end..];
            }
        }
        // 찾지 못하면 낱말 수를 믿는다.
        &words[expected.min(words.len())..]
    }
}

fn split_words(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_string).collect()
}

/// 받아쓰기가 "말이 끊겼다"는 뜻으로 끝에 붙이는 말줄임표를 뗀다.
/// 말하는 도중의 받아쓰기는 늘 끊긴 소리이므로 이 표시는 뜻이 없고, 다음에 다시 받아쓰면 사라진다.
fn without_cut_off_mark(transcript: &str) -> &str {
    transcript
        .trim()
        .trim_end_matches("...")
        .trim_end_matches('…')
}

/// 끊을 낱말 수를, 절의 최대 길이를 넘지 않도록 줄인다. 적어도 한 낱말은 끊는다.
fn within_max_length(words: &[String], cut: usize) -> usize {
    (1..=cut)
        .rev()
        .find(|shorter| joined_len(&words[..*shorter]) <= MAX_CLAUSE_CHARS)
        .unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = TARGET_SAMPLE_RATE as u64;

    /// 받아쓰기를 1초 간격으로 차례로 넣고, 각 단계에서 (새로 확정된 절들, 남은 글)을 모은다.
    fn feed(committer: &mut ClauseCommitter, transcripts: &[&str]) -> Vec<(Vec<String>, String)> {
        transcripts
            .iter()
            .enumerate()
            .map(|(index, transcript)| {
                let progress = committer.interim(transcript, (index as u64 + 1) * SECOND);
                let clauses = progress
                    .clauses
                    .into_iter()
                    .map(|clause| clause.text)
                    .collect();
                (clauses, progress.pending)
            })
            .collect()
    }

    fn texts(clauses: Vec<Clause>) -> Vec<String> {
        clauses.into_iter().map(|clause| clause.text).collect()
    }

    fn nothing() -> Vec<String> {
        Vec::new()
    }

    #[test]
    fn a_sentence_is_committed_once_it_has_stopped_changing() {
        let mut committer = ClauseCommitter::default();

        let steps = feed(
            &mut committer,
            &[
                "Good morning.",
                "Good morning everyone. Let's",
                "Good morning everyone. Let's get started with",
            ],
        );

        assert_eq!(
            steps,
            [
                (nothing(), "Good morning.".to_string()),
                // 경계는 생겼지만 "everyone."은 이번에 처음 나온 낱말이라 아직 믿지 않는다.
                (nothing(), "Good morning everyone. Let's".to_string()),
                // 앞부분이 두 번 연속 같았다.
                (
                    vec!["Good morning everyone.".to_string()],
                    "Let's get started with".to_string()
                ),
            ]
        );
    }

    #[test]
    fn an_early_boundary_is_used_even_while_a_later_one_is_still_settling() {
        let mut committer = ClauseCommitter::default();

        let steps = feed(
            &mut committer,
            &[
                "Today we will talk about the release schedule because the deadline",
                "Today we will talk about the release schedule because the deadline is on Friday. Sarah will",
                "Today we will talk about the release schedule because the deadline is on Friday. Sarah will finish the login",
            ],
        );

        // 2초: "Friday." 뒤의 경계는 이번에 처음 나와 못 믿지만, "because" 앞은 이미 안정됐다.
        assert_eq!(
            steps[1].0,
            ["Today we will talk about the release schedule"]
        );
        // 3초: 이제 "Friday." 까지도 두 번 연속 같았다.
        assert_eq!(steps[2].0, ["because the deadline is on Friday."]);
        assert_eq!(steps[2].1, "Sarah will finish the login");
    }

    #[test]
    fn committed_text_is_never_changed_by_later_transcripts() {
        let mut committer = ClauseCommitter::default();
        feed(
            &mut committer,
            &[
                "Good morning everyone. Let's get",
                "Good morning everyone. Let's get started",
            ],
        );

        // 이미 확정한 앞부분이 뒤늦게 다르게 받아써졌다. 확정한 것은 그대로 두고 뒤만 본다.
        let progress =
            committer.interim("Good morning, everyone! Let's get started now", 3 * SECOND);

        assert_eq!(progress.clauses, []);
        assert_eq!(progress.pending, "Let's get started now");
    }

    #[test]
    fn the_end_of_the_committed_part_is_found_even_if_the_word_count_shifted() {
        let mut committer = ClauseCommitter::default();
        feed(
            &mut committer,
            &[
                "We counted 8, 9, 10 items. Then we stopped",
                "We counted 8, 9, 10 items. Then we stopped for",
            ],
        );

        // "8, 9, 10" 이 "eight nine and ten" 으로 바뀌어 앞부분의 낱말 수가 하나 늘었다.
        let progress = committer.interim(
            "We counted eight nine and ten items. Then we stopped for lunch",
            3 * SECOND,
        );

        assert_eq!(progress.pending, "Then we stopped for lunch");
    }

    #[test]
    fn speech_with_no_boundary_is_cut_after_six_seconds_keeping_the_last_word() {
        let mut committer = ClauseCommitter::default();

        let steps = feed(
            &mut committer,
            &[
                "the quick",
                "the quick brown fox",
                "the quick brown fox jumps over",
                "the quick brown fox jumps over the lazy",
                "the quick brown fox jumps over the lazy dog near",
                "the quick brown fox jumps over the lazy dog near the old",
                "the quick brown fox jumps over the lazy dog near the old river bank",
            ],
        );

        // 6초까지는 기다리고, 7초에 끊는다.
        assert!(steps[..6].iter().all(|(clauses, _)| clauses.is_empty()));
        let (clauses, pending) = &steps[6];
        assert_eq!(
            clauses,
            &["the quick brown fox jumps over the lazy dog near the old river"]
        );
        assert_eq!(pending, "bank");
    }

    #[test]
    fn the_six_second_wait_restarts_after_each_commit() {
        let mut committer = ClauseCommitter::default();
        feed(
            &mut committer,
            &[
                "Good morning everyone. Let's get",
                "Good morning everyone. Let's get started", // 2초에 확정
            ],
        );

        // 7초: 확정 후 5초가 지났다. 아직 강제로 끊지 않는다.
        let at_seven = committer.interim(
            "Good morning everyone. Let's get started with our",
            7 * SECOND,
        );
        // 9초: 확정 후 7초가 지났다.
        let at_nine = committer.interim(
            "Good morning everyone. Let's get started with our weekly",
            9 * SECOND,
        );

        assert_eq!(at_seven.clauses, []);
        assert_eq!(texts(at_nine.clauses), ["Let's get started with our"]);
    }

    #[test]
    fn a_trailing_ellipsis_from_cut_off_audio_is_ignored() {
        let mut committer = ClauseCommitter::default();

        let progress = committer.interim("Hi, my name is...", SECOND);

        assert_eq!(progress.pending, "Hi, my name is");
    }

    #[test]
    fn finishing_commits_everything_that_was_still_pending() {
        let mut committer = ClauseCommitter::default();
        feed(
            &mut committer,
            &[
                "Good morning everyone. Let's get",
                "Good morning everyone. Let's get started",
            ],
        );

        let clauses = committer.finish("Good morning everyone. Let's get started.", 3 * SECOND);

        assert_eq!(texts(clauses), ["Let's get started."]);
    }

    #[test]
    fn finishing_without_any_interim_commits_the_whole_utterance() {
        let mut committer = ClauseCommitter::default();

        let clauses = committer.finish("Thank you all.", SECOND);

        assert_eq!(
            clauses,
            [Clause {
                text: "Thank you all.".into(),
                started_at_sample: 0
            }]
        );
    }

    #[test]
    fn finishing_with_nothing_new_commits_nothing() {
        let mut committer = ClauseCommitter::default();
        feed(
            &mut committer,
            &[
                "Good morning everyone. Let's get",
                "Good morning everyone. Let's get",
            ],
        );

        // 최종 받아쓰기가 확정한 부분에서 끝났다(뒷말은 잡음이었다).
        assert_eq!(committer.finish("Good morning everyone.", 2 * SECOND), []);
    }

    #[test]
    fn after_finishing_the_next_utterance_starts_fresh() {
        let mut committer = ClauseCommitter::default();
        committer.finish("Good morning everyone.", SECOND);

        let progress = committer.interim("Good morning", SECOND);

        assert_eq!(progress.pending, "Good morning");
        assert!(committer.has_pending());
    }

    #[test]
    fn later_clauses_start_about_where_the_previous_commit_happened() {
        let mut committer = ClauseCommitter::default();
        let first = committer.interim("Good morning everyone. Let's get", SECOND);
        let second = committer.interim("Good morning everyone. Let's get started", 2 * SECOND);
        let rest = committer.finish("Good morning everyone. Let's get started.", 3 * SECOND);

        assert_eq!(first.clauses, []);
        assert_eq!(second.clauses[0].started_at_sample, 0);
        assert_eq!(rest[0].started_at_sample, 2 * SECOND);
    }

    #[test]
    fn a_very_long_stretch_is_split_so_no_clause_exceeds_the_maximum() {
        let mut committer = ClauseCommitter::default();
        let long_speech = "word ".repeat(60); // 300자

        let clauses = texts(committer.finish(&long_speech, SECOND));

        assert_eq!(clauses.len(), 3);
        assert!(
            clauses
                .iter()
                .all(|clause| clause.chars().count() <= MAX_CLAUSE_CHARS)
        );
        assert_eq!(clauses.join(" "), long_speech.trim());
    }
}
