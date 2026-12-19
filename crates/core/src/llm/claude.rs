//! Claude Messages API의 요청·응답 형식.
//!
//! 공식 Rust SDK가 없어서 HTTP로 직접 주고받는다.
//! 형식 문서: https://platform.claude.com/docs/en/api/messages

use std::io::BufRead;

use serde_json::{Value, json};

use crate::ports::{Effort, LlmError, LlmRequest};

/// Anthropic에 직접 연결할 때의 주소. 설정에서 주소를 비워 두면 이것을 쓴다.
pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";
const MESSAGES_PATH: &str = "/v1/messages";
pub const API_VERSION: &str = "2026-10-21";

/// 요청을 보낼 주소. `base_url`이 비어 있으면 Anthropic에 직접 보낸다.
///
/// 사내 게이트웨이의 주소에는 경로가 붙어 있기도 하다(`https://gateway.example.com/claude/v2`).
/// 그 경로를 그대로 둔 채 뒤에 `/v1/messages`를 붙인다. 요청 주소 전체를 붙여 넣은
/// 경우에는 겹쳐 붙이지 않는다.
pub fn messages_url(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    let base = base.strip_suffix(MESSAGES_PATH).unwrap_or(base);
    let base = if base.is_empty() {
        DEFAULT_BASE_URL
    } else {
        base
    };
    format!("{base}{MESSAGES_PATH}")
}

/// 모델이 요청을 거절하면 서버가 알아서 다른 모델로 다시 시도하게 하는 기능의 베타 이름.
pub const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

/// 응답 길이의 상한. 스트리밍이라 넉넉히 잡아도 실제 생성한 만큼만 과금된다.
/// 생각하는 데 쓰는 토큰도 여기에 포함되므로 낮게 잡으면 답이 중간에 잘릴 수 있다.
const MAX_OUTPUT_TOKENS: u32 = 64_000;

/// 설정 화면의 목록에 보여줄 모델. 이 요청 형식으로 동작이 확인된 현재 세대 모델만 둔다.
/// 게이트웨이가 다른 이름을 쓰는 경우를 위해, 화면에서는 이름을 직접 입력할 수도 있다.
pub const MODELS: [&str; 4] = [
    "claude-opus-5-5",
    "claude-sonnet-5-5",
    "claude-haiku-5-5",
    "claude-fable-5-2",
];

/// 거절 시 자동 대체 실행을 쓸 수 있는 모델인지. Haiku는 지원하지 않는다.
pub fn supports_fallback(model: &str) -> bool {
    !model.contains("haiku")
}

/// `POST /v1/messages`에 보낼 본문.
pub fn request_body(model: &str, request: &LlmRequest) -> Value {
    let mut body = json!({
        "model": model,
        "max_tokens": MAX_OUTPUT_TOKENS,
        "stream": true,
        "system": request.instructions,
        "messages": [{ "role": "user", "content": request.input }],
        "output_config": {
            "effort": match request.effort {
                Effort::Quick => "low",
                Effort::Thorough => "high",
            }
        },
    });
    if supports_fallback(model) {
        body["fallbacks"] = json!("default");
    }
    body
}

/// 스트리밍 응답(SSE)을 끝까지 읽는다.
/// 글 조각이 올 때마다 `on_text`를 부르고, 끝나면 전체 글을 돌려준다.
///
/// 응답은 이런 줄들의 연속이다. `data:`로 시작하는 줄만 보면 된다.
/// ```text
/// event: content_block_delta
/// data: {"type":"content_block_delta","delta":{"type":"text_delta","text":"안녕"}}
/// ```
pub fn read_stream(
    stream: impl BufRead,
    on_text: &mut dyn FnMut(&str),
) -> Result<String, LlmError> {
    let mut full_text = String::new();
    for line in stream.lines() {
        let line = line.map_err(|error| LlmError::Failed(error.to_string()))?;
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let event: Value = serde_json::from_str(data.trim())
            .map_err(|error| LlmError::Failed(format!("응답을 해석할 수 없습니다: {error}")))?;

        match event["type"].as_str() {
            Some("content_block_delta") => {
                // 생각 과정 등 글이 아닌 조각에는 `text`가 없다.
                if let Some(text) = event["delta"]["text"].as_str() {
                    full_text.push_str(text);
                    on_text(text);
                }
            }
            Some("message_delta") if event["delta"]["stop_reason"] == "refusal" => {
                return Err(LlmError::Refused);
            }
            Some("error") => {
                let message = event["error"]["message"]
                    .as_str()
                    .unwrap_or("알 수 없는 오류");
                return Err(LlmError::Failed(message.to_string()));
            }
            _ => {}
        }
    }
    Ok(full_text)
}

/// 오류 응답(HTTP 4xx/5xx)의 본문에서 사람이 읽을 메시지를 꺼낸다.
pub fn error_message(status: u16, body: &str) -> String {
    let message = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|json| Some(json["error"]["message"].as_str()?.to_string()))
        .unwrap_or_else(|| body.to_string());
    match status {
        // 게이트웨이는 주소의 경로가 틀려도 401로 답하므로 키와 주소를 함께 짚어 준다.
        401 => format!(
            "Claude API 키가 받아들여지지 않았습니다. 설정에서 API 키와 Claude API 주소를 확인해 주세요. (서버의 답: {message})"
        ),
        _ => format!("Claude 오류 {status}: {message}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(effort: Effort) -> LlmRequest {
        LlmRequest {
            instructions: "Translate to Korean.".into(),
            input: "Hello.".into(),
            effort,
        }
    }

    /// 스트림을 읽고 (결과, 도착한 조각들)을 돌려준다.
    fn read(stream: &str) -> (Result<String, LlmError>, Vec<String>) {
        let mut pieces = Vec::new();
        let result = read_stream(stream.as_bytes(), &mut |text| pieces.push(text.to_string()));
        (result, pieces)
    }

    #[test]
    fn requests_go_to_anthropic_unless_another_address_is_given() {
        let direct = "https://api.anthropic.com/v1/messages";

        assert_eq!(messages_url(""), direct);
        assert_eq!(messages_url("   "), direct);
        assert_eq!(messages_url("https://api.anthropic.com/"), direct);
    }

    #[test]
    fn a_gateway_address_keeps_its_path_in_front_of_the_api_path() {
        assert_eq!(
            messages_url("https://llm-gateway.example.com/claude-code/v2"),
            "https://llm-gateway.example.com/claude-code/v2/v1/messages"
        );
        assert_eq!(
            messages_url(" https://llm-gateway.example.com/claude-code/v2/ "),
            "https://llm-gateway.example.com/claude-code/v2/v1/messages"
        );
    }

    #[test]
    fn a_pasted_full_request_address_is_not_doubled() {
        assert_eq!(
            messages_url("https://llm-gateway.example.com/claude/v1/messages"),
            "https://llm-gateway.example.com/claude/v1/messages"
        );
    }

    #[test]
    fn the_request_carries_instructions_input_and_streaming() {
        let body = request_body("claude-opus-5-5", &request(Effort::Quick));

        assert_eq!(body["model"], "claude-opus-5-5");
        assert_eq!(body["stream"], true);
        assert_eq!(body["system"], "Translate to Korean.");
        assert_eq!(
            body["messages"],
            json!([{ "role": "user", "content": "Hello." }])
        );
    }

    #[test]
    fn effort_is_low_for_quick_work_and_high_for_thorough_work() {
        let quick = request_body("claude-opus-5-5", &request(Effort::Quick));
        let thorough = request_body("claude-opus-5-5", &request(Effort::Thorough));

        assert_eq!(quick["output_config"]["effort"], "low");
        assert_eq!(thorough["output_config"]["effort"], "high");
    }

    #[test]
    fn sampling_parameters_are_never_sent() {
        // 이 API 버전은 temperature 등을 보내면 요청을 거부한다.
        let body = request_body("claude-opus-5-5", &request(Effort::Quick));

        for forbidden in ["temperature", "top_p", "top_k"] {
            assert!(body.get(forbidden).is_none(), "{forbidden}");
        }
    }

    #[test]
    fn fallback_is_requested_except_on_haiku() {
        let opus = request_body("claude-opus-5-5", &request(Effort::Quick));
        let haiku = request_body("claude-haiku-5-5", &request(Effort::Quick));

        assert_eq!(opus["fallbacks"], "default");
        assert!(haiku.get("fallbacks").is_none());
    }

    #[test]
    fn text_pieces_are_delivered_as_they_arrive_and_joined_at_the_end() {
        let stream = include_str!("../../../../fixtures/claude_stream_translation.txt");

        let (result, pieces) = read(stream);

        assert_eq!(result.unwrap(), "좋은 아침입니다, 여러분.");
        assert_eq!(pieces, ["좋은 아침", "입니다, 여러분."]);
    }

    #[test]
    fn a_refusal_is_reported_as_such() {
        let stream = r#"data: {"type":"message_delta","delta":{"stop_reason":"refusal"}}"#;

        assert_eq!(read(stream).0, Err(LlmError::Refused));
    }

    #[test]
    fn an_error_in_the_middle_of_the_stream_is_reported() {
        let stream = concat!(
            r#"data: {"type":"content_block_delta","delta":{"type":"text_delta","text":"안"}}"#,
            "\n",
            r#"data: {"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#,
        );

        assert_eq!(read(stream).0, Err(LlmError::Failed("Overloaded".into())));
    }

    #[test]
    fn error_responses_are_turned_into_readable_messages() {
        let body =
            r#"{"type":"error","error":{"type":"rate_limit_error","message":"Too many requests"}}"#;

        assert_eq!(
            error_message(429, body),
            "Claude 오류 429: Too many requests"
        );
        assert_eq!(
            error_message(500, "gateway down"),
            "Claude 오류 500: gateway down"
        );
    }

    #[test]
    fn a_rejected_key_points_at_both_the_key_and_the_address() {
        let message = error_message(401, r#"{"error":{"message":"no access token"}}"#);

        assert!(message.contains("API 키"), "{message}");
        assert!(message.contains("Claude API 주소"), "{message}");
        assert!(message.contains("no access token"), "{message}");
    }
}
