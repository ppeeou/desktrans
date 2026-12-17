//! Ollama(로컬 LLM 서버) HTTP API의 요청·응답 형식.
//!
//! 형식 문서: https://github.com/ollama/ollama/blob/main/docs/api.md

use std::io::BufRead;

use serde_json::{Value, json};

use crate::ports::{LlmError, LlmRequest};

/// Ollama를 설치하면 기본으로 열리는 주소.
pub const DEFAULT_URL: &str = "http://localhost:11434";

pub fn chat_url(base_url: &str) -> String {
    format!("{}/api/chat", base_url.trim_end_matches('/'))
}

/// 설치된 모델 목록을 주는 주소.
pub fn models_url(base_url: &str) -> String {
    format!("{}/api/tags", base_url.trim_end_matches('/'))
}

/// `POST /api/chat`에 보낼 본문.
pub fn request_body(model: &str, request: &LlmRequest) -> Value {
    json!({
        "model": model,
        "stream": true,
        "messages": [
            { "role": "system", "content": request.instructions },
            { "role": "user", "content": request.input },
        ],
    })
}

/// 스트리밍 응답을 끝까지 읽는다.
/// 글 조각이 올 때마다 `on_text`를 부르고, 끝나면 전체 글을 돌려준다.
///
/// 응답은 한 줄에 JSON 하나씩이다.
/// ```text
/// {"message":{"role":"assistant","content":"안녕"},"done":false}
/// {"message":{"role":"assistant","content":""},"done":true}
/// ```
pub fn read_stream(
    stream: impl BufRead,
    on_text: &mut dyn FnMut(&str),
) -> Result<String, LlmError> {
    let mut full_text = String::new();
    for line in stream.lines() {
        let line = line.map_err(|error| LlmError::Failed(error.to_string()))?;
        if line.trim().is_empty() {
            continue;
        }
        let event: Value = serde_json::from_str(&line)
            .map_err(|error| LlmError::Failed(format!("응답을 해석할 수 없습니다: {error}")))?;

        if let Some(message) = event["error"].as_str() {
            return Err(LlmError::Failed(message.to_string()));
        }
        // 생각하는 모델은 생각 과정을 `thinking`에 따로 담아 보낸다. 답인 `content`만 쓴다.
        if let Some(text) = event["message"]["content"]
            .as_str()
            .filter(|text| !text.is_empty())
        {
            full_text.push_str(text);
            on_text(text);
        }
    }
    Ok(full_text)
}

/// `GET /api/tags` 응답에서 모델 이름들을 꺼낸다.
pub fn model_names(tags_response: &str) -> Result<Vec<String>, LlmError> {
    let response: Value = serde_json::from_str(tags_response)
        .map_err(|error| LlmError::Failed(format!("모델 목록을 해석할 수 없습니다: {error}")))?;
    let names = response["models"]
        .as_array()
        .map(|models| {
            models
                .iter()
                .filter_map(|model| Some(model["name"].as_str()?.to_string()))
                .collect()
        })
        .unwrap_or_default();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::Effort;

    #[test]
    fn urls_tolerate_a_trailing_slash_in_the_base() {
        assert_eq!(
            chat_url("http://localhost:11434/"),
            "http://localhost:11434/api/chat"
        );
        assert_eq!(
            models_url("http://localhost:11434"),
            "http://localhost:11434/api/tags"
        );
    }

    #[test]
    fn the_request_sends_instructions_as_the_system_message() {
        let request = LlmRequest {
            instructions: "Translate to Korean.".into(),
            input: "Hello.".into(),
            effort: Effort::Quick,
        };

        let body = request_body("qwen3:8b", &request);

        assert_eq!(body["model"], "qwen3:8b");
        assert_eq!(body["stream"], true);
        assert_eq!(
            body["messages"],
            json!([
                { "role": "system", "content": "Translate to Korean." },
                { "role": "user", "content": "Hello." },
            ])
        );
    }

    #[test]
    fn text_pieces_are_delivered_as_they_arrive_and_joined_at_the_end() {
        let stream = include_str!("../../../../fixtures/ollama_stream_translation.txt");
        let mut pieces = Vec::new();

        let result = read_stream(stream.as_bytes(), &mut |text| pieces.push(text.to_string()));

        assert_eq!(result.unwrap(), "좋은 아침입니다, 여러분.");
        assert_eq!(pieces, ["좋은 아침", "입니다, 여러분."]);
    }

    #[test]
    fn an_error_line_is_reported() {
        let stream = r#"{"error":"model 'nope' not found"}"#;

        let result = read_stream(stream.as_bytes(), &mut |_| {});

        assert_eq!(
            result,
            Err(LlmError::Failed("model 'nope' not found".into()))
        );
    }

    #[test]
    fn model_names_are_read_from_the_tags_response() {
        let response =
            r#"{"models":[{"name":"qwen3:8b","size":1},{"name":"gemma3:12b","size":2}]}"#;

        assert_eq!(model_names(response).unwrap(), ["qwen3:8b", "gemma3:12b"]);
        assert_eq!(
            model_names(r#"{"models":[]}"#).unwrap(),
            Vec::<String>::new()
        );
    }
}
