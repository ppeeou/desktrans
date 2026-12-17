//! 회의 폴더의 이름을 짓는다.
//!
//! 회의 중에는 `2026-12-17_1432_진행중`, 끝나면 요약에서 나온 제목을 붙여
//! `2026-12-17_1432_주간 릴리스 일정 회의`처럼 바꾼다. 날짜와 시각이 앞에 있어서
//! 폴더를 이름순으로 정렬하면 시간순이 된다.
//!
//! 제목은 언어 모델이 쓴 글이라 폴더 이름에 쓸 수 없는 글자가 들어 있을 수 있다.
//! Windows와 macOS 양쪽에서 안전한 이름이 되도록 다듬는다.

use chrono::NaiveDateTime;

/// 제목 부분의 최대 길이(글자 수). 경로가 너무 길어지지 않게 한다.
const MAX_TITLE_CHARS: usize = 40;

/// 제목을 알 수 없을 때 쓰는 이름.
const UNTITLED: &str = "회의";

/// Windows가 파일 이름에 허용하지 않는 글자들. macOS는 이 중 `/`와 `:`만 문제가 된다.
const FORBIDDEN_CHARS: [char; 9] = ['\\', '/', ':', '*', '?', '"', '<', '>', '|'];

/// 회의가 진행되는 동안의 폴더 이름.
pub fn in_progress_folder_name(started_at: NaiveDateTime) -> String {
    format!("{}_진행중", date_and_time(started_at))
}

/// 회의가 끝난 뒤의 폴더 이름. `title`은 다듬어서 쓴다.
pub fn finished_folder_name(started_at: NaiveDateTime, title: &str) -> String {
    format!("{}_{}", date_and_time(started_at), safe_title(title))
}

/// `name`이 이미 쓰이고 있으면 뒤에 ` (2)`, ` (3)`...을 붙여 겹치지 않는 이름을 찾는다.
pub fn unused_name(name: &str, is_taken: impl Fn(&str) -> bool) -> String {
    if !is_taken(name) {
        return name.to_string();
    }
    (2..)
        .map(|number| format!("{name} ({number})"))
        .find(|candidate| !is_taken(candidate))
        .expect("번호는 끝없이 늘릴 수 있으므로 언젠가는 빈 이름을 찾는다")
}

fn date_and_time(at: NaiveDateTime) -> String {
    at.format("%Y-%m-%d_%H%M").to_string()
}

/// 제목을 폴더 이름에 쓸 수 있게 다듬는다.
fn safe_title(title: &str) -> String {
    // 줄바꿈이나 연속된 공백을 먼저 공백 하나로 줄인다. 줄바꿈도 제어 문자라서,
    // 아래에서 그냥 지우면 앞뒤 낱말이 붙어 버린다.
    let single_spaced = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let allowed_only: String = single_spaced
        .chars()
        .filter(|character| !FORBIDDEN_CHARS.contains(character) && !character.is_control())
        .collect();
    let shortened: String = allowed_only.chars().take(MAX_TITLE_CHARS).collect();
    // Windows는 공백이나 마침표로 끝나는 폴더 이름을 제대로 다루지 못한다.
    let trimmed = shortened.trim_matches(|character| character == ' ' || character == '.');

    if trimmed.is_empty() {
        UNTITLED.to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;

    fn at_1432() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 17)
            .unwrap()
            .and_hms_opt(14, 32, 5)
            .unwrap()
    }

    #[test]
    fn a_meeting_in_progress_is_named_by_its_start_time() {
        assert_eq!(in_progress_folder_name(at_1432()), "2026-12-17_1432_진행중");
    }

    #[test]
    fn a_finished_meeting_gets_its_title_after_the_start_time() {
        assert_eq!(
            finished_folder_name(at_1432(), "주간 릴리스 일정 회의"),
            "2026-12-17_1432_주간 릴리스 일정 회의"
        );
    }

    #[test]
    fn characters_not_allowed_in_folder_names_are_removed() {
        assert_eq!(
            finished_folder_name(at_1432(), r#"Q4 계획: "출시/홍보" <초안>?"#),
            "2026-12-17_1432_Q4 계획 출시홍보 초안"
        );
    }

    #[test]
    fn line_breaks_and_repeated_spaces_become_single_spaces() {
        assert_eq!(
            finished_folder_name(at_1432(), "  릴리스\n일정   회의  "),
            "2026-12-17_1432_릴리스 일정 회의"
        );
    }

    #[test]
    fn long_titles_are_cut_to_forty_characters() {
        let long_title = "가".repeat(100);

        let name = finished_folder_name(at_1432(), &long_title);

        assert_eq!(name, format!("2026-12-17_1432_{}", "가".repeat(40)));
    }

    #[test]
    fn trailing_dots_and_spaces_are_removed() {
        assert_eq!(
            finished_folder_name(at_1432(), "회의 요약..."),
            "2026-12-17_1432_회의 요약"
        );
    }

    #[test]
    fn a_title_with_nothing_usable_falls_back_to_a_generic_name() {
        assert_eq!(
            finished_folder_name(at_1432(), "???"),
            "2026-12-17_1432_회의"
        );
        assert_eq!(finished_folder_name(at_1432(), ""), "2026-12-17_1432_회의");
    }

    #[test]
    fn a_free_name_is_used_as_is() {
        assert_eq!(unused_name("회의", |_| false), "회의");
    }

    #[test]
    fn a_taken_name_gets_the_first_free_number() {
        let taken = ["회의", "회의 (2)"];

        assert_eq!(
            unused_name("회의", |name| taken.contains(&name)),
            "회의 (3)"
        );
    }
}
