//! 받아쓰는 중인 글에서 "여기까지는 한 절로 끊어도 된다"는 자리를 찾는다.
//!
//! 실시간 자막은 말이 끝나기를 기다리지 않고 앞부분부터 확정해 번역해야 한다. 그런데 한 번
//! 확정한 자막은 고치지 않으므로, 확실한 자리에서만 끊어야 한다. 경계는 두 등급이다.
//!
//! - **강경계**: 문장부호(. ! ?)로 끝난 낱말의 뒤. 뒤로 글자가 조금만 더 나오면 믿는다.
//! - **약경계**: 접속사(and, but, because...)의 **앞**. 영어에서 접속사는 다음 절의 첫머리에
//!   오기 때문이다. 문장부호보다 덜 확실하므로 뒤로 글자가 더 많이 나와야 믿는다.
//!
//! 경계 "뒤로 글자가 더 나왔는지"를 보는 이유는, 받아쓰기의 끝부분은 소리가 더 들어오면
//! 바뀌기 쉽기 때문이다. 예를 들어 Whisper는 소리가 문장 중간에서 끊겨도 끝에 마침표를
//! 찍곤 하는데("I want to."), 뒷말이 들어오면 그 마침표는 사라진다.
//!
//! 접속사 목록과 문턱값은 영어 실시간 자막에서 검증된 규칙을 따랐다. 관계사 that/which,
//! 전치사로도 쓰이는 as/for 등은 일부러 넣지 않았다. 넣으면 낱말 중간 같은 엉뚱한 자리에서
//! 끊기는 일이 늘어난다.

/// 절 경계를 만드는 접속사. 이 낱말의 **앞**이 약경계가 된다.
const CONJUNCTIONS: [&str; 20] = [
    "and",
    "or",
    "but",
    "so",
    "because",
    "when",
    "if",
    "then",
    "while",
    "since",
    "although",
    "though",
    "however",
    "therefore",
    "where",
    "until",
    "unless",
    "whenever",
    "once",
    "whereas",
];

/// 문장이 끝난 자리에서 끊을 때, 앞 조각이 이보다 짧으면 끊지 않는다
/// ("Yes." 같은 토막이 따로 나가지 않게).
const MIN_CHARS_BEFORE_STRONG_BOUNDARY: usize = 12;

/// 접속사 앞에서 끊을 때, 앞 조각이 이보다 짧으면 끊지 않는다.
///
/// 영어 회화는 1초에 14자쯤(분당 150낱말) 나오므로 40자는 약 3초 분량, 일고여덟 낱말이다.
/// 이보다 짧은 조각("Good morning everyone" + "and welcome...")은 따로 번역하면 어색하다.
/// 한국어는 동사가 문장 끝에 오기 때문에, 영어 절이 어느 정도 통째로 있어야 어순을 맞춰
/// 옮길 수 있다. 동시통역사가 화자보다 2~4초 뒤처져 따라가는 것도 같은 이유다.
/// 완결된 문장에는 이 제한을 두지 않는다. 짧아도 그 자체로 온전한 단위이기 때문이다.
const MIN_CHARS_BEFORE_WEAK_BOUNDARY: usize = 40;

/// 강경계를 믿으려면 경계 뒤로 나와 있어야 하는 글자 수.
const CHARS_AFTER_STRONG_BOUNDARY: usize = 4;

/// 약경계를 믿으려면 경계 뒤로 나와 있어야 하는 글자 수.
const CHARS_AFTER_WEAK_BOUNDARY: usize = 8;

/// 낱말들 가운데, 지금 끊어도 되는 가장 뒤쪽 자리를 찾는다.
///
/// `stable_words`는 앞에서부터 "더 바뀌지 않는다고 믿는" 낱말 수다. 그 안에서만 끊는다.
/// 돌려주는 값은 "앞에서부터 낱말 몇 개를 한 절로 끊을지"다. 끊을 자리가 아직 없으면 `None`.
pub fn clause_cut(words: &[String], stable_words: usize) -> Option<usize> {
    let mut best_cut = None;
    for cut in 1..words.len().min(stable_words + 1) {
        let (chars_needed_after, chars_needed_before) = if ends_sentence(&words[cut - 1]) {
            (
                CHARS_AFTER_STRONG_BOUNDARY,
                MIN_CHARS_BEFORE_STRONG_BOUNDARY,
            )
        } else if is_conjunction(&words[cut]) && !is_conjunction(&words[cut - 1]) {
            // 접속사가 이어지면("and then") 첫 접속사 앞에서만 끊는다.
            (CHARS_AFTER_WEAK_BOUNDARY, MIN_CHARS_BEFORE_WEAK_BOUNDARY)
        } else {
            continue;
        };
        let is_trustworthy = joined_len(&words[cut..]) >= chars_needed_after;
        let is_long_enough = joined_len(&words[..cut]) >= chars_needed_before;
        if is_trustworthy && is_long_enough {
            best_cut = Some(cut);
        }
    }
    best_cut
}

/// 기다릴 만큼 기다렸는데도 경계가 없을 때 끊을 자리.
///
/// 마지막 낱말은 남긴다. 받아쓰기가 아직 고쳐 쓸 수 있는 것은 대개 마지막 낱말이기 때문이다.
/// 낱말이 하나뿐이면 그것을 끊어 앞으로 나아가게 한다.
pub fn forced_cut(words: &[String]) -> usize {
    words.len().saturating_sub(1).max(1).min(words.len())
}

/// 낱말들을 공백으로 이었을 때의 글자 수.
pub fn joined_len(words: &[String]) -> usize {
    let letters: usize = words.iter().map(|word| word.chars().count()).sum();
    letters + words.len().saturating_sub(1)
}

/// 문장을 끝내는 낱말인지. 말줄임표로 끝난 낱말은 문장이 끝난 것이 아니라 끊긴 것이다.
pub fn ends_sentence(word: &str) -> bool {
    word.ends_with(['.', '!', '?']) && !word.ends_with("..")
}

fn is_conjunction(word: &str) -> bool {
    CONJUNCTIONS.contains(&bare(word).as_str())
}

/// 비교를 위해 소문자로 바꾸고 문장부호를 뗀 낱말. "But," → "but".
pub fn bare(word: &str) -> String {
    word.chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_string).collect()
    }

    /// 글 전체가 안정됐다고 보고, 끊긴 앞부분을 돌려준다. 끊을 자리가 없으면 `None`.
    fn cut(text: &str) -> Option<String> {
        let words = words(text);
        clause_cut(&words, words.len()).map(|count| words[..count].join(" "))
    }

    #[test]
    fn cuts_after_a_sentence_once_a_few_more_characters_follow() {
        assert_eq!(
            cut("Good morning everyone. Let's get"),
            Some("Good morning everyone.".into())
        );
    }

    #[test]
    fn a_sentence_end_at_the_very_tail_is_not_trusted_yet() {
        // 소리가 문장 중간에서 끊겨도 받아쓰기는 끝에 마침표를 찍곤 한다.
        assert_eq!(cut("First, I want to."), None);
        assert_eq!(cut("Good morning everyone. Le"), None);
    }

    #[test]
    fn cuts_before_a_conjunction_once_enough_follows() {
        assert_eq!(
            cut("we are going to release the new version on Friday because the tests"),
            Some("we are going to release the new version on Friday".into())
        );
    }

    #[test]
    fn a_conjunction_needs_more_text_after_it_than_a_sentence_end() {
        // "but we" 는 6자. 약경계를 믿기엔 모자라다.
        assert_eq!(
            cut("we are going to release the new version on Friday but we"),
            None
        );
    }

    #[test]
    fn a_clause_shorter_than_about_three_seconds_is_not_cut_off_at_a_conjunction() {
        // "Good morning everyone"(21자, 1초 남짓)만 따로 나가면 번역이 어색해진다.
        assert_eq!(
            cut("Good morning everyone and welcome to the weekly meeting"),
            None
        );
        // 같은 길이라도 문장이 끝났으면 끊는다. 완결된 문장은 짧아도 온전한 단위다.
        assert_eq!(
            cut("Good morning everyone. Welcome to the weekly meeting"),
            Some("Good morning everyone.".into())
        );
    }

    #[test]
    fn a_chain_of_conjunctions_is_cut_only_before_the_first() {
        assert_eq!(
            cut("we finished the whole design for the new login page and then we started coding"),
            Some("we finished the whole design for the new login page".into())
        );
    }

    #[test]
    fn a_conjunction_at_the_very_start_makes_no_boundary() {
        assert_eq!(cut("and that is the whole plan for now"), None);
    }

    #[test]
    fn a_piece_too_short_to_stand_alone_is_not_cut_off() {
        // "Yes." 만 따로 나가지 않고 뒷말과 함께 간다.
        assert_eq!(cut("Yes. That works for"), None);
    }

    #[test]
    fn the_last_trustworthy_boundary_is_used() {
        assert_eq!(
            cut("It ships on Friday. Sarah owns the login page. Any ques"),
            Some("It ships on Friday. Sarah owns the login page.".into())
        );
    }

    #[test]
    fn only_boundaries_inside_the_stable_part_are_used() {
        let words = words("It ships on Friday. Sarah owns the login page. Any questions");

        // 앞의 네 낱말만 안정됐다. 뒤쪽 경계가 아직 못 미더워도 앞쪽 경계에서는 끊는다.
        assert_eq!(clause_cut(&words, 4), Some(4));
        // 첫 문장조차 다 안정되지 않았으면 끊지 않는다.
        assert_eq!(clause_cut(&words, 3), None);
    }

    #[test]
    fn an_ellipsis_is_not_a_sentence_end() {
        assert_eq!(cut("Hi, my name is... well it is"), None);
    }

    #[test]
    fn words_that_only_contain_a_conjunction_are_not_conjunctions() {
        // "sand", "android" 에는 "and" 가 들어 있지만 접속사가 아니다.
        assert_eq!(cut("the android phone on the sand looks really nice"), None);
    }

    #[test]
    fn punctuation_and_case_do_not_hide_a_conjunction() {
        assert_eq!(
            cut("we shipped the whole release right on time last week, But, honestly it was close"),
            Some("we shipped the whole release right on time last week,".into())
        );
    }

    #[test]
    fn a_forced_cut_keeps_the_last_word_back() {
        assert_eq!(forced_cut(&words("some odd text")), 2);
    }

    #[test]
    fn a_forced_cut_of_a_single_word_takes_it_so_progress_is_made() {
        assert_eq!(forced_cut(&words("supercalifragilistic")), 1);
        assert_eq!(forced_cut(&[]), 0);
    }

    #[test]
    fn joined_length_counts_the_spaces_between_words() {
        assert_eq!(joined_len(&words("ab cd e")), 7);
        assert_eq!(joined_len(&words("한글 둘")), 4);
        assert_eq!(joined_len(&[]), 0);
    }
}
