//! 회의록을 언어 모델에게 보내 요약과 제목을 받는다.
//!
//! 모델에게는 "첫 줄에 `제목: ...`, 그 아래에 마크다운 요약"이라는 단순한 형식을 요청한다.
//! JSON 같은 엄격한 형식보다 작은 로컬 모델도 잘 지키고, 조금 어긋나도 읽어낼 수 있다.
//!
//! 회의가 길면 로컬 모델은 한 번에 읽지 못할 수 있다. 그때는 회의록을 구간으로 나눠
//! 구간마다 간추린 뒤, 간추린 것들을 모아 최종 요약을 쓴다.
//!
//! 반대로 회의록이 너무 짧으면 모델에게 맡기지 않는다. 요약할 내용이 없을 때 모델은
//! "내용이 없다"고 하지 않고 그럴듯한 회의를 지어내기 때문이다(작은 모델일수록 심하다).
//! 지침으로 막는 데는 한계가 있어서, 이 경우는 코드가 직접 "요약하지 않았다"고 적는다.

use crate::ports::{Effort, Llm, LlmError, LlmRequest};
use crate::transcript_md::{TRANSCRIPT_FILE, TranscriptEntry, speaker_name};

/// 요약 결과.
#[derive(Debug, Clone, PartialEq)]
pub struct MeetingSummary {
    /// 회의 주제. 폴더 이름과 요약 파일의 제목으로 쓴다.
    pub title: String,
    /// 마크다운으로 쓴 요약 본문.
    pub body: String,
}

/// 모델이 제목을 주지 않았을 때 쓰는 제목.
pub const UNTITLED: &str = "회의";

/// 내용이 짧아 요약하지 않은 회의의 제목.
pub const TOO_SHORT_TITLE: &str = "짧은 기록";

const TITLE_LABEL: &str = "제목:";

const SUMMARY_INSTRUCTIONS: &str = "\
회의 내용을 받아쓴 기록을 읽고, 그 회의에 참석하지 못한 동료가 읽을 요약을 한국어로 씁니다.

기록은 자동 음성 인식 결과라서 잘못 들은 단어나 끊긴 문장이 있을 수 있습니다. 문맥으로 \
바로잡아 읽으세요. 각 줄 앞의 '상대'는 PC에서 나온 소리(다른 참석자나 영상)이고, '나'는 이 \
PC 사용자의 마이크입니다.

첫 줄에는 `제목: ` 뒤에 회의 주제를 20자 안팎으로 쓰세요. 이 제목은 폴더 이름으로 쓰이므로 \
무슨 회의였는지 한눈에 알 수 있어야 합니다. 그 아래에는 마크다운으로 요약을 쓰세요. \
핵심 내용, 결정된 사항, 할 일(담당자와 기한이 언급됐다면 함께) 순서로 쓰고, 해당하는 \
내용이 없는 항목은 생략하세요.

요약에는 기록에 실제로 나온 내용만 담으세요. 기록에 없는 날짜, 이름, 숫자, 결정을 \
덧붙이면 읽는 사람이 사실로 믿게 됩니다. 기록이 몇 줄뿐이면 요약도 한두 문장이면 됩니다.";

const SECTION_INSTRUCTIONS: &str = "\
긴 회의를 받아쓴 기록의 한 구간을 읽고, 이 구간에서 나온 내용을 한국어로 간추립니다. \
간추린 글들은 나중에 모아서 회의 전체의 요약을 쓰는 데 쓰입니다. 그러니 논의된 주제, \
결정된 사항, 할 일, 언급된 이름·숫자·날짜를 빠뜨리지 말고 적으세요.

기록은 자동 음성 인식 결과라서 잘못 들은 단어가 있을 수 있습니다. 문맥으로 바로잡아 \
읽으세요. '상대'는 PC에서 나온 소리, '나'는 이 PC 사용자의 마이크입니다.";

const COMBINED_INPUT_NOTE: &str =
    "아래는 회의를 구간별로 간추린 글입니다. 이것을 회의 기록으로 보고 요약을 쓰세요.\n\n";

/// 요약 방식에 관한 선택.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SummaryOptions {
    /// 회의록이 이 글자 수보다 길면 구간으로 나눠 요약한다.
    /// 한 번에 읽을 수 있는 양이 적은 모델(로컬 모델)에 준다. `None`이면 나누지 않는다.
    pub max_section_chars: Option<usize>,
    /// 받아쓴 낱말이 이보다 적으면 모델에게 요약을 맡기지 않는다.
    pub min_words: usize,
}

/// 회의록을 요약한다.
pub fn summarize(
    llm: &dyn Llm,
    entries: &[TranscriptEntry],
    options: SummaryOptions,
) -> Result<MeetingSummary, LlmError> {
    let words = word_count(entries);
    if words < options.min_words {
        return Ok(too_short_to_summarize(words));
    }

    let lines: Vec<String> = entries.iter().map(line_for_model).collect();
    let sections = match options.max_section_chars {
        Some(max_chars) => split_into_sections(&lines, max_chars),
        None => vec![lines.join("\n")],
    };

    let transcript = if let [whole] = sections.as_slice() {
        whole.clone()
    } else {
        let digests = sections
            .iter()
            .map(|section| ask(llm, SECTION_INSTRUCTIONS, section))
            .collect::<Result<Vec<_>, _>>()?;
        format!("{COMBINED_INPUT_NOTE}{}", digests.join("\n\n"))
    };

    let reply = ask(llm, SUMMARY_INSTRUCTIONS, &transcript)?;
    Ok(parse_summary(&reply))
}

/// 받아쓴 말이 모두 몇 낱말인지.
fn word_count(entries: &[TranscriptEntry]) -> usize {
    entries
        .iter()
        .map(|entry| entry.original.split_whitespace().count())
        .sum()
}

/// 요약할 만큼의 내용이 없을 때, 모델 대신 코드가 쓰는 요약.
fn too_short_to_summarize(words: usize) -> MeetingSummary {
    MeetingSummary {
        title: TOO_SHORT_TITLE.to_string(),
        body: format!(
            "받아쓴 내용이 짧아(낱말 {words}개) 요약하지 않았습니다. \
             전체 내용은 `{TRANSCRIPT_FILE}`에 있습니다."
        ),
    }
}

fn ask(llm: &dyn Llm, instructions: &str, input: &str) -> Result<String, LlmError> {
    let request = LlmRequest {
        instructions: instructions.to_string(),
        input: input.to_string(),
        effort: Effort::Thorough,
    };
    // 요약은 다 만들어진 뒤에 한꺼번에 쓰므로 중간 조각은 필요 없다.
    llm.complete(&request, &mut |_| {})
}

/// 회의록 한 줄을 모델이 읽을 형태로. 번역이 아니라 원문을 보낸다. 원문이 더 정확하다.
fn line_for_model(entry: &TranscriptEntry) -> String {
    format!(
        "[{}] {}: {}",
        entry.spoken_at.format("%H:%M:%S"),
        speaker_name(entry.origin),
        entry.original
    )
}

/// 줄들을 순서대로 묶어, 각 묶음이 `max_chars`를 넘지 않게 나눈다.
/// 한 줄이 혼자서 `max_chars`를 넘으면 그 줄만으로 한 묶음이 된다.
fn split_into_sections(lines: &[String], max_chars: usize) -> Vec<String> {
    let mut sections: Vec<String> = Vec::new();
    for line in lines {
        match sections.last_mut() {
            Some(current) if current.chars().count() + 1 + line.chars().count() <= max_chars => {
                current.push('\n');
                current.push_str(line);
            }
            _ => sections.push(line.clone()),
        }
    }
    if sections.is_empty() {
        sections.push(String::new());
    }
    sections
}

/// 모델의 답에서 제목과 본문을 가려낸다.
///
/// 첫 줄이 `제목: ...`이면 그것을 제목으로, 나머지를 본문으로 한다. 모델이 `**제목:** ...`이나
/// `# 제목: ...`처럼 꾸며 써도 알아본다. 제목 줄이 없으면 답 전체를 본문으로 한다.
fn parse_summary(reply: &str) -> MeetingSummary {
    let reply = reply.trim();
    let (first_line, rest) = reply.split_once('\n').unwrap_or((reply, ""));

    let undecorated = first_line.replace(['#', '*', '`'], "");
    match undecorated.trim().strip_prefix(TITLE_LABEL) {
        Some(title) if !title.trim().is_empty() => MeetingSummary {
            title: title.trim().to_string(),
            body: rest.trim().to_string(),
        },
        _ => MeetingSummary {
            title: UNTITLED.to_string(),
            body: reply.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;
    use crate::audio::AudioOrigin;
    use crate::testing::FakeLlm;

    fn entry(second: u32, origin: AudioOrigin, original: &str) -> TranscriptEntry {
        TranscriptEntry {
            spoken_at: NaiveDate::from_ymd_opt(2026, 12, 17)
                .unwrap()
                .and_hms_opt(14, 32, second)
                .unwrap(),
            origin,
            original: original.to_string(),
            translation: Some("(번역)".to_string()),
        }
    }

    /// 아무리 짧아도 모델에게 맡기고, 나누지 않고 한 번에 요약한다.
    const WHOLE: SummaryOptions = SummaryOptions {
        max_section_chars: None,
        min_words: 0,
    };

    fn in_sections_of(max_section_chars: usize) -> SummaryOptions {
        SummaryOptions {
            max_section_chars: Some(max_section_chars),
            min_words: 0,
        }
    }

    fn two_entries() -> Vec<TranscriptEntry> {
        vec![
            entry(5, AudioOrigin::SystemAudio, "We ship on Friday."),
            entry(9, AudioOrigin::Microphone, "네, 알겠습니다."),
        ]
    }

    #[test]
    fn the_model_reads_the_original_words_with_time_and_speaker() {
        let llm = FakeLlm::replying(&["제목: 출시 일정\n\n금요일에 출시한다."]);
        let requests = llm.requests();

        summarize(&llm, &two_entries(), WHOLE).unwrap();

        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0].input,
            "[14:32:05] 상대: We ship on Friday.\n[14:32:09] 나: 네, 알겠습니다."
        );
        assert_eq!(requests[0].effort, Effort::Thorough);
    }

    #[test]
    fn the_first_line_becomes_the_title_and_the_rest_the_body() {
        let llm = FakeLlm::replying(&["제목: 출시 일정 회의\n\n## 요약\n금요일에 출시한다.\n"]);

        let summary = summarize(&llm, &two_entries(), WHOLE).unwrap();

        assert_eq!(
            summary,
            MeetingSummary {
                title: "출시 일정 회의".into(),
                body: "## 요약\n금요일에 출시한다.".into(),
            }
        );
    }

    #[test]
    fn a_decorated_title_line_is_still_recognized() {
        for reply in [
            "**제목:** 출시 일정 회의\n본문",
            "# 제목: 출시 일정 회의\n본문",
            "  제목:출시 일정 회의\n본문",
        ] {
            assert_eq!(parse_summary(reply).title, "출시 일정 회의", "{reply}");
            assert_eq!(parse_summary(reply).body, "본문", "{reply}");
        }
    }

    #[test]
    fn a_reply_without_a_title_line_is_kept_whole_under_a_generic_title() {
        let summary = parse_summary("## 요약\n금요일에 출시한다.");

        assert_eq!(summary.title, UNTITLED);
        assert_eq!(summary.body, "## 요약\n금요일에 출시한다.");
    }

    #[test]
    fn a_short_transcript_is_summarized_in_one_request_even_with_a_limit() {
        let llm = FakeLlm::replying(&["제목: 출시 일정\n요약"]);
        let requests = llm.requests();

        summarize(&llm, &two_entries(), in_sections_of(10_000)).unwrap();

        assert_eq!(requests.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_long_transcript_is_digested_section_by_section_and_then_combined() {
        // 한 줄이 약 40자이므로, 구간 하나에 한 줄씩 들어간다.
        let llm = FakeLlm::replying(&[
            "구간 1: 금요일 출시를 논의했다.",
            "구간 2: 사용자가 동의했다.",
            "제목: 출시 일정\n금요일에 출시하기로 했다.",
        ]);
        let requests = llm.requests();

        let summary = summarize(&llm, &two_entries(), in_sections_of(45)).unwrap();

        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 3);
        assert_eq!(requests[0].input, "[14:32:05] 상대: We ship on Friday.");
        assert_eq!(requests[1].input, "[14:32:09] 나: 네, 알겠습니다.");
        assert!(
            requests[2]
                .input
                .contains("구간 1: 금요일 출시를 논의했다.")
        );
        assert!(requests[2].input.contains("구간 2: 사용자가 동의했다."));
        assert_eq!(summary.title, "출시 일정");
    }

    #[test]
    fn sections_are_filled_up_to_the_limit_without_splitting_a_line() {
        let lines: Vec<String> = ["aaaa", "bbbb", "cccc", "a line longer than the limit"]
            .iter()
            .map(|line| line.to_string())
            .collect();

        let sections = split_into_sections(&lines, 9);

        assert_eq!(
            sections,
            ["aaaa\nbbbb", "cccc", "a line longer than the limit"]
        );
    }

    #[test]
    fn a_transcript_with_too_few_words_is_not_given_to_the_model() {
        // 낱말 6개. 이런 기록을 받으면 모델은 없는 회의를 지어내곤 한다.
        let entries = vec![
            entry(5, AudioOrigin::Microphone, "Hello, my name is..."),
            entry(9, AudioOrigin::Microphone, "Once upon"),
        ];
        // 요약을 요청하면 답이 없는 가짜 모델이 패닉한다.
        let model_that_must_not_be_called = FakeLlm::replying(&[]);
        let options = SummaryOptions {
            max_section_chars: None,
            min_words: 40,
        };

        let summary = summarize(&model_that_must_not_be_called, &entries, options).unwrap();

        assert_eq!(summary.title, "짧은 기록");
        assert_eq!(
            summary.body,
            "받아쓴 내용이 짧아(낱말 6개) 요약하지 않았습니다. 전체 내용은 `회의록.md`에 있습니다."
        );
    }

    #[test]
    fn a_transcript_with_enough_words_is_summarized_by_the_model() {
        let entries: Vec<TranscriptEntry> = (0..10)
            .map(|second| {
                entry(
                    second,
                    AudioOrigin::SystemAudio,
                    "We will ship it on Friday.",
                )
            })
            .collect();
        let llm = FakeLlm::replying(&["제목: 출시 일정\n금요일에 출시한다."]);
        let options = SummaryOptions {
            max_section_chars: None,
            min_words: 40,
        };

        let summary = summarize(&llm, &entries, options).unwrap();

        assert_eq!(summary.title, "출시 일정");
    }

    #[test]
    fn a_failure_from_the_model_is_passed_on() {
        let llm = FakeLlm::returning(vec![Err(LlmError::MissingApiKey)]);

        assert_eq!(
            summarize(&llm, &two_entries(), WHOLE),
            Err(LlmError::MissingApiKey)
        );
    }
}
