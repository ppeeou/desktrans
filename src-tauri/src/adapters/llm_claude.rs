//! Claude에 요청을 보내는 어댑터.
//!
//! 요청 본문을 만들고 응답을 해석하는 일은 `desktrans_core::llm::claude`가 한다.
//! 여기서는 HTTP 요청을 보내고, 응답을 그쪽에 넘겨주기만 한다.

use std::io::BufReader;
use std::sync::OnceLock;
use std::time::Duration;

use desktrans_core::llm::claude;
use desktrans_core::ports::{Llm, LlmError, LlmRequest};
use reqwest::blocking::Client;

pub struct ClaudeLlm {
    /// 사용자가 아직 키를 넣지 않았으면 없다. 그러면 요청할 때 그 사실을 알린다.
    api_key: Option<String>,
    model: String,
    endpoint: String,
    /// 처음 요청할 때 만든다. 이 HTTP 클라이언트는 비동기 런타임 위에서 만들 수 없는데,
    /// 어댑터 자체는 그런 곳에서 만들어지기 때문이다.
    client: OnceLock<Client>,
}

impl ClaudeLlm {
    pub fn new(api_key: Option<String>, model: String) -> Self {
        Self::with_endpoint(api_key, model, claude::MESSAGES_URL.to_string())
    }

    /// 요청을 보낼 주소를 직접 정한다. 테스트에서 가짜 서버를 가리키게 할 때 쓴다.
    pub fn with_endpoint(api_key: Option<String>, model: String, endpoint: String) -> Self {
        Self {
            api_key,
            model,
            endpoint,
            client: OnceLock::new(),
        }
    }
}

impl Llm for ClaudeLlm {
    fn complete(
        &self,
        request: &LlmRequest,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<String, LlmError> {
        let api_key = self.api_key.as_deref().ok_or(LlmError::MissingApiKey)?;

        let mut http_request = self
            .client
            .get_or_init(streaming_client)
            .post(&self.endpoint)
            .header("x-api-key", api_key)
            .header("anthropic-version", claude::API_VERSION)
            .json(&claude::request_body(&self.model, request));
        if claude::supports_fallback(&self.model) {
            http_request = http_request.header("anthropic-beta", claude::FALLBACK_BETA);
        }

        let response = http_request
            .send()
            .map_err(|error| LlmError::Failed(format!("Claude에 연결할 수 없습니다: {error}")))?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().unwrap_or_default();
            return Err(LlmError::Failed(claude::error_message(
                status.as_u16(),
                &body,
            )));
        }
        claude::read_stream(BufReader::new(response), on_text)
    }
}

/// 스트리밍 응답은 얼마나 오래 이어질지 알 수 없으므로 전체 시간제한은 두지 않고,
/// 연결이 안 되는 경우만 빨리 포기한다.
pub(super) fn streaming_client() -> Client {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(None)
        .build()
        // 기본 설정에 값 두 개만 바꾼 것이라 실패할 이유가 없다. 실패한다면 TLS를 초기화할 수
        // 없는 환경이고, 그때는 어떤 요청도 보낼 수 없다.
        .expect("HTTP 클라이언트를 만들 수 없습니다")
}

#[cfg(test)]
mod tests {
    use desktrans_core::ports::Effort;
    use wiremock::matchers::{body_partial_json, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    const STREAM: &str = include_str!("../../../fixtures/claude_stream_translation.txt");

    fn request() -> LlmRequest {
        LlmRequest {
            instructions: "Translate to Korean.".into(),
            input: "Good morning, everyone.".into(),
            effort: Effort::Quick,
        }
    }

    /// 가짜 서버를 가리키는 어댑터로 요청을 보내고 (결과, 도착한 조각들)을 돌려준다.
    /// 어댑터는 스레드를 멈추고 기다리는 방식이라 별도 스레드에서 돌린다.
    async fn complete(
        server: &MockServer,
        api_key: Option<&str>,
        model: &str,
    ) -> (Result<String, LlmError>, Vec<String>) {
        let llm = ClaudeLlm::with_endpoint(
            api_key.map(str::to_string),
            model.to_string(),
            format!("{}/v1/messages", server.uri()),
        );
        tokio::task::spawn_blocking(move || {
            let mut pieces = Vec::new();
            let result = llm.complete(&request(), &mut |text| pieces.push(text.to_string()));
            (result, pieces)
        })
        .await
        .unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sends_the_key_version_and_request_then_streams_the_reply() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/messages"))
            .and(header("x-api-key", "test-key"))
            .and(header("anthropic-version", "2026-10-21"))
            .and(header("anthropic-beta", "server-side-fallback-2026-07-01"))
            .and(body_partial_json(serde_json::json!({
                "model": "claude-opus-5-5",
                "stream": true,
                "system": "Translate to Korean.",
                "fallbacks": "default",
            })))
            .respond_with(ResponseTemplate::new(200).set_body_raw(STREAM, "text/event-stream"))
            .mount(&server)
            .await;

        let (result, pieces) = complete(&server, Some("test-key"), "claude-opus-5-5").await;

        assert_eq!(result.unwrap(), "좋은 아침입니다, 여러분.");
        assert_eq!(pieces, ["좋은 아침", "입니다, 여러분."]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn haiku_requests_do_not_ask_for_the_fallback_beta() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(STREAM, "text/event-stream"))
            .mount(&server)
            .await;

        let (result, _) = complete(&server, Some("test-key"), "claude-haiku-5-5").await;

        assert!(result.is_ok());
        let sent = &server.received_requests().await.unwrap()[0];
        assert!(!sent.headers.contains_key("anthropic-beta"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn without_a_key_it_fails_before_contacting_the_server() {
        let server = MockServer::start().await;

        let (result, _) = complete(&server, None, "claude-opus-5-5").await;

        assert_eq!(result, Err(LlmError::MissingApiKey));
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_error_response_is_reported_with_the_servers_message() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(429).set_body_string(
                r#"{"type":"error","error":{"type":"rate_limit_error","message":"Too many requests"}}"#,
            ))
            .mount(&server)
            .await;

        let (result, _) = complete(&server, Some("test-key"), "claude-opus-5-5").await;

        assert_eq!(
            result,
            Err(LlmError::Failed(
                "Claude 오류 429: Too many requests".into()
            ))
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_refusal_is_reported_as_such() {
        let server = MockServer::start().await;
        let refusal = "event: message_delta\n\
                       data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"refusal\"}}\n\n";
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(refusal, "text/event-stream"))
            .mount(&server)
            .await;

        let (result, _) = complete(&server, Some("test-key"), "claude-opus-5-5").await;

        assert_eq!(result, Err(LlmError::Refused));
    }
}
