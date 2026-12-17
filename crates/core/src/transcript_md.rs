//! 회의록과 요약을 마크다운 글로 만든다.
//!
//! 여기서는 글의 모양만 정한다. 파일로 쓰는 일은 `MeetingStore`가 한다.

use chrono::NaiveDateTime;

use crate::audio::AudioOrigin;

/// 회의 폴더 안의 파일 이름.
pub const TRANSCRIPT_FILE: &str = "회의록.md";
pub const SUMMARY_FILE: &str = "요약.md";

/// 회의록의 한 줄: 누가 언제 무슨 말을 했는지.
#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptEntry {
    pub spoken_at: NaiveDateTime,
    pub origin: AudioOrigin,
    /// 들린 그대로의 말.
    pub original: String,
    /// 한국어 번역. 번역하지 않는 발화이거나 아직 번역 전이면 없다.
    pub translation: Option<String>,
}

/// 회의록에서 말한 사람을 부르는 이름.
pub fn speaker_name(origin: AudioOrigin) -> &'static str {
    match origin {
        AudioOrigin::SystemAudio => "상대",
        AudioOrigin::Microphone => "나",
    }
}

/// `회의록.md`의 내용.
///
/// ```text
/// # 회의록
///
/// - 시작: 2026-12-17 14:32
///
/// **[14:32:05] 상대** Let's get started.
/// > 시작하죠.
///
/// **[14:32:09] 나** 네, 알겠습니다.
/// ```
pub fn transcript_markdown(started_at: NaiveDateTime, entries: &[TranscriptEntry]) -> String {
    let mut markdown = format!(
        "# 회의록\n\n- 시작: {}\n",
        started_at.format("%Y-%m-%d %H:%M")
    );
    for entry in entries {
        markdown.push_str(&format!(
            "\n**[{}] {}** {}\n",
            entry.spoken_at.format("%H:%M:%S"),
            speaker_name(entry.origin),
            entry.original
        ));
        if let Some(translation) = &entry.translation {
            markdown.push_str(&format!("> {translation}\n"));
        }
    }
    markdown
}

/// `요약.md`의 내용. `body`는 언어 모델이 쓴 마크다운 요약이다.
pub fn summary_markdown(started_at: NaiveDateTime, title: &str, body: &str) -> String {
    format!(
        "# {title}\n\n- 일시: {}\n\n{}\n",
        started_at.format("%Y-%m-%d %H:%M"),
        body.trim()
    )
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;

    fn at(hour: u32, minute: u32, second: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 17)
            .unwrap()
            .and_hms_opt(hour, minute, second)
            .unwrap()
    }

    #[test]
    fn an_empty_transcript_has_just_the_heading_and_start_time() {
        assert_eq!(
            transcript_markdown(at(14, 32, 0), &[]),
            "# 회의록\n\n- 시작: 2026-12-17 14:32\n"
        );
    }

    #[test]
    fn each_entry_shows_time_speaker_and_words_with_the_translation_quoted_below() {
        let entries = [
            TranscriptEntry {
                spoken_at: at(14, 32, 5),
                origin: AudioOrigin::SystemAudio,
                original: "Let's get started.".into(),
                translation: Some("시작하죠.".into()),
            },
            TranscriptEntry {
                spoken_at: at(14, 32, 9),
                origin: AudioOrigin::Microphone,
                original: "네, 알겠습니다.".into(),
                translation: None,
            },
        ];

        assert_eq!(
            transcript_markdown(at(14, 32, 0), &entries),
            "# 회의록\n\
             \n\
             - 시작: 2026-12-17 14:32\n\
             \n\
             **[14:32:05] 상대** Let's get started.\n\
             > 시작하죠.\n\
             \n\
             **[14:32:09] 나** 네, 알겠습니다.\n"
        );
    }

    #[test]
    fn the_summary_file_has_the_title_as_heading_then_the_date_and_the_body() {
        let markdown = summary_markdown(
            at(14, 32, 0),
            "주간 릴리스 일정 회의",
            "\n## 요약\n금요일에 출시한다.\n\n",
        );

        assert_eq!(
            markdown,
            "# 주간 릴리스 일정 회의\n\
             \n\
             - 일시: 2026-12-17 14:32\n\
             \n\
             ## 요약\n\
             금요일에 출시한다.\n"
        );
    }
}
