//! Claude에 요청을 보내는 어댑터.
//!
//! 요청 본문을 만들고 응답을 해석하는 일은 `desktrans_core::llm::claude`가 한다.
//! 여기서는 HTTP 요청을 보내고, 응답을 그쪽에 넘겨주기만 한다.

use std::error::Error;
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
    /// 요청을 보낼 주소 전체. 예: `https://api.anthropic.com/v1/messages`.
    endpoint: String,
    /// 처음 요청할 때 만든다. 이 HTTP 클라이언트는 비동기 런타임 위에서 만들 수 없는데,
    /// 어댑터 자체는 그런 곳에서 만들어지기 때문이다.
    client: OnceLock<Client>,
}

impl ClaudeLlm {
    /// `base_url`은 설정의 Claude API 주소다. 비어 있으면 Anthropic에 직접 연결한다.
    pub fn new(api_key: Option<String>, model: String, base_url: &str) -> Self {
        Self {
            api_key,
            model,
            endpoint: claude::messages_url(base_url),
            client: OnceLock::new(),
        }
    }

    /// 실패 메시지에 어느 주소로 요청했는지를 덧붙인다.
    /// 게이트웨이를 쓸 때는 주소가 틀린 것이 가장 흔한 원인이라, 눈으로 확인할 수 있게 한다.
    fn failed(&self, message: &str) -> LlmError {
        LlmError::Failed(format!("{message} (요청 주소: {})", self.endpoint))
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

        let response = http_request.send().map_err(|error| {
            self.failed(&format!(
                "Claude에 연결할 수 없습니다: {}",
                innermost_cause(&error)
            ))
        })?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().unwrap_or_default();
            return Err(self.failed(&claude::error_message(status.as_u16(), &body)));
        }
        claude::read_stream(BufReader::new(response), on_text)
    }
}

/// 오류가 생긴 가장 안쪽의 이유. HTTP 클라이언트의 오류는 겉에 "요청을 보내지 못했다"만
/// 적혀 있고, 진짜 이유(이름을 찾을 수 없음, 인증서 문제 등)는 안쪽에 들어 있다.
fn innermost_cause(error: &dyn Error) -> String {
    let mut cause = error;
    while let Some(inner) = cause.source() {
        cause = inner;
    }
    cause.to_string()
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
    async fn complete(
        server: &MockServer,
        api_key: Option<&str>,
        model: &str,
    ) -> (Result<String, LlmError>, Vec<String>) {
        complete_at(&server.uri(), api_key, model).await
    }

    /// `base_url`을 Claude API 주소로 설정한 어댑터로 요청을 보낸다.
    /// 어댑터는 스레드를 멈추고 기다리는 방식이라 별도 스레드에서 돌린다.
    async fn complete_at(
        base_url: &str,
        api_key: Option<&str>,
        model: &str,
    ) -> (Result<String, LlmError>, Vec<String>) {
        let llm = ClaudeLlm::new(api_key.map(str::to_string), model.to_string(), base_url);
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
    async fn a_gateway_address_with_a_path_is_requested_under_that_path() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/claude-code/v2/v1/messages"))
            .and(header("x-api-key", "gateway-key"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(STREAM, "text/event-stream"))
            .mount(&server)
            .await;
        let gateway = format!("{}/claude-code/v2", server.uri());

        let (result, _) = complete_at(&gateway, Some("gateway-key"), "claude-sonnet-5-5").await;

        assert_eq!(result.unwrap(), "좋은 아침입니다, 여러분.");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_rejected_request_says_which_address_was_asked() {
        // 경로 없이 도메인만 넣으면 게이트웨이는 401로 답한다.
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(401)
                    .set_body_string(r#"{"error":{"message":"no access token"}}"#),
            )
            .mount(&server)
            .await;

        let (result, _) = complete(&server, Some("gateway-key"), "claude-sonnet-5-5").await;

        let Err(LlmError::Failed(message)) = result else {
            panic!("실패해야 한다: {result:?}");
        };
        assert!(message.contains("no access token"), "{message}");
        assert!(
            message.contains(&format!("(요청 주소: {}/v1/messages)", server.uri())),
            "{message}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_unreachable_address_is_named_in_the_error() {
        // 아무도 듣고 있지 않은 이 PC의 주소. 포트를 하나 받았다가 바로 놓아 준다.
        let nowhere = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            format!("http://{}", listener.local_addr().unwrap())
        };

        let (result, _) = complete_at(&nowhere, Some("test-key"), "claude-opus-5-5").await;

        let Err(LlmError::Failed(message)) = result else {
            panic!("실패해야 한다: {result:?}");
        };
        assert!(
            message.starts_with("Claude에 연결할 수 없습니다"),
            "{message}"
        );
        assert!(
            message.contains(&format!("(요청 주소: {nowhere}/v1/messages)")),
            "{message}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "인터넷으로 실제 Claude API에 요청을 보낸다(틀린 키라 답은 거절뿐이다)"]
    async fn the_real_api_is_reached_at_the_default_address() {
        let (result, _) = complete_at("", Some("not-a-real-key"), "claude-haiku-5-5").await;

        let Err(LlmError::Failed(message)) = result else {
            panic!("틀린 키는 거절되어야 한다: {result:?}");
        };
        assert!(message.contains("API 키"), "{message}");
        assert!(
            message.contains("(요청 주소: https://api.anthropic.com/v1/messages)"),
            "{message}"
        );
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
            Err(LlmError::Failed(format!(
                "Claude 오류 429: Too many requests (요청 주소: {}/v1/messages)",
                server.uri()
            )))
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
