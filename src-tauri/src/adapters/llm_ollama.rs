//! 이 PC에서 도는 Ollama에 요청을 보내는 어댑터.
//!
//! 요청 본문을 만들고 응답을 해석하는 일은 `desktrans_core::llm::ollama`가 한다.
//! 여기서는 HTTP 요청을 보내고, 응답을 그쪽에 넘겨주기만 한다.

use std::io::BufReader;
use std::sync::OnceLock;

use desktrans_core::llm::ollama;
use desktrans_core::ports::{Llm, LlmError, LlmRequest};
use reqwest::blocking::{Client, Response};

use super::llm_claude::streaming_client;

pub struct OllamaLlm {
    base_url: String,
    model: String,
    /// 처음 요청할 때 만든다(이유는 `ClaudeLlm` 참고).
    client: OnceLock<Client>,
}

impl OllamaLlm {
    pub fn new(base_url: String, model: String) -> Self {
        Self {
            base_url,
            model,
            client: OnceLock::new(),
        }
    }
}

impl Llm for OllamaLlm {
    fn complete(
        &self,
        request: &LlmRequest,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<String, LlmError> {
        let response = self
            .client
            .get_or_init(streaming_client)
            .post(ollama::chat_url(&self.base_url))
            .json(&ollama::request_body(&self.model, request))
            .send()
            .map_err(|_| unreachable_server(&self.base_url))?;
        ollama::read_stream(BufReader::new(successful(response)?), on_text)
    }
}

/// Ollama에 설치된 모델 이름들을 가져온다. 설정 화면의 모델 목록에 쓴다.
///
/// 응답을 기다리며 스레드를 멈추므로 비동기 런타임 위에서 직접 부르면 안 된다.
pub fn installed_models(base_url: &str) -> Result<Vec<String>, LlmError> {
    let response = streaming_client()
        .get(ollama::models_url(base_url))
        .send()
        .map_err(|_| unreachable_server(base_url))?;
    let body = successful(response)?
        .text()
        .map_err(|error| LlmError::Failed(error.to_string()))?;
    ollama::model_names(&body)
}

/// 성공 응답이면 그대로 돌려주고, 아니면 서버가 알려준 이유를 오류로 바꾼다.
fn successful(response: Response) -> Result<Response, LlmError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().unwrap_or_default();
    let reason = serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|json| Some(json["error"].as_str()?.to_string()))
        .unwrap_or(body);
    Err(LlmError::Failed(format!(
        "Ollama 오류 {}: {reason}",
        status.as_u16()
    )))
}

fn unreachable_server(base_url: &str) -> LlmError {
    LlmError::Failed(format!(
        "Ollama({base_url})에 연결할 수 없습니다. Ollama가 실행 중인지 확인해 주세요."
    ))
}

#[cfg(test)]
mod tests {
    use desktrans_core::ports::Effort;
    use wiremock::matchers::{body_partial_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    const STREAM: &str = include_str!("../../../fixtures/ollama_stream_translation.txt");

    fn request() -> LlmRequest {
        LlmRequest {
            instructions: "Translate to Korean.".into(),
            input: "Good morning, everyone.".into(),
            effort: Effort::Quick,
        }
    }

    /// 어댑터는 스레드를 멈추고 기다리는 방식이라 별도 스레드에서 돌린다.
    async fn complete(base_url: String, model: &str) -> (Result<String, LlmError>, Vec<String>) {
        let llm = OllamaLlm::new(base_url, model.to_string());
        tokio::task::spawn_blocking(move || {
            let mut pieces = Vec::new();
            let result = llm.complete(&request(), &mut |text| pieces.push(text.to_string()));
            (result, pieces)
        })
        .await
        .unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sends_the_chat_request_and_streams_the_reply() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/chat"))
            .and(body_partial_json(
                serde_json::json!({ "model": "qwen3:8b", "stream": true }),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_raw(STREAM, "application/x-ndjson"))
            .mount(&server)
            .await;

        let (result, pieces) = complete(server.uri(), "qwen3:8b").await;

        assert_eq!(result.unwrap(), "좋은 아침입니다, 여러분.");
        assert_eq!(pieces, ["좋은 아침", "입니다, 여러분."]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_unknown_model_is_reported_with_ollamas_reason() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(404).set_body_string(r#"{"error":"model 'nope' not found"}"#),
            )
            .mount(&server)
            .await;

        let (result, _) = complete(server.uri(), "nope").await;

        assert_eq!(
            result,
            Err(LlmError::Failed(
                "Ollama 오류 404: model 'nope' not found".into()
            ))
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_server_that_is_not_running_gets_a_helpful_message() {
        // 아무도 듣고 있지 않은 포트.
        let (result, _) = complete("http://127.0.0.1:9".to_string(), "qwen3:8b").await;

        let message = result.unwrap_err().to_string();
        assert!(message.contains("Ollama가 실행 중인지"), "{message}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn lists_the_installed_models() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/tags"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(r#"{"models":[{"name":"qwen3:8b"},{"name":"gemma3:12b"}]}"#),
            )
            .mount(&server)
            .await;
        let base_url = server.uri();

        let models = tokio::task::spawn_blocking(move || installed_models(&base_url))
            .await
            .unwrap();

        assert_eq!(models.unwrap(), ["qwen3:8b", "gemma3:12b"]);
    }
}
