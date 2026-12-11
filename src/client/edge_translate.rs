//! 微软 Edge 网页翻译客户端（无需 API Key）。
//!
//! 端点与字段约束见 `docs/research/translation-options.md` 与
//! `docs/architecture.md` 第 15 节：`POST .../translate/translatetext`，body 是
//! 单元素字符串数组，响应是 `[{ "translations": [{ "text": ... }] }]`。
//!
//! 本模块只负责一次请求、语言映射、错误归类与一次重试；批次、队列与句终屏障
//! 由翻译 worker 负责。

use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use crate::client::translate::TranslateRequest;

/// 微软 Edge 网页翻译端点。
const ENDPOINT: &str = "https://edge.microsoft.com/translate/translatetext";

/// 建立连接超时。
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// 单次翻译请求超时（实测短句约 0.3s，留足余量）。
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// 网络错误 / 5xx 的重试间隔。
const RETRY_BACKOFF: Duration = Duration::from_millis(300);

/// 服务端限流（429）的重试间隔。
const RATE_LIMIT_BACKOFF: Duration = Duration::from_secs(1);

/// 最多尝试次数（首次 + 一次重试），避免持续失败时一直拖住字幕。
const MAX_ATTEMPTS: usize = 2;

/// 错误响应体最多保留多少字节（避免把整页 HTML 塞进横幅）。
const ERROR_BODY_LIMIT: usize = 200;

/// `EdgeTranslateClient`（克隆便宜：内部 `reqwest::Client` 共享连接池）。
#[derive(Clone)]
pub struct EdgeTranslateClient {
    http: reqwest::Client,
    endpoint: String,
}

impl EdgeTranslateClient {
    /// 使用内置端点。
    pub fn new() -> Result<Self> {
        Self::with_endpoint(ENDPOINT)
    }

    /// 指定端点（测试与内部调试用）。
    pub fn with_endpoint(endpoint: impl Into<String>) -> Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .user_agent(concat!("bivox/", env!("CARGO_PKG_VERSION")))
            .build()
            .context("创建微软翻译 HTTP 客户端失败")?;
        Ok(Self {
            http,
            endpoint: endpoint.into(),
        })
    }

    /// 翻译一段文本，返回清理过首尾空白的译文。
    ///
    /// 网络错误、429、5xx 会重试一次；4xx（参数错误）立即失败。
    pub async fn translate(&self, request: &TranslateRequest) -> Result<String> {
        if request.text.trim().is_empty() {
            bail!("翻译请求文本为空");
        }
        let from = edge_language(&request.source_language);
        let to = edge_language(&request.target_language);

        let mut last_error: Option<String> = None;
        for attempt in 0..MAX_ATTEMPTS {
            match self.send(from, to, &request.text).await {
                Ok(text) => return Ok(text),
                Err(error) => {
                    let can_retry = error.retryable && attempt + 1 < MAX_ATTEMPTS;
                    last_error = Some(error.message);
                    if !can_retry {
                        break;
                    }
                    tokio::time::sleep(error.backoff).await;
                }
            }
        }
        Err(anyhow::anyhow!(
            last_error.unwrap_or_else(|| "翻译失败".to_string())
        ))
    }

    async fn send(
        &self,
        from: &str,
        to: &str,
        text: &str,
    ) -> std::result::Result<String, AttemptError> {
        let response = self
            .http
            .post(&self.endpoint)
            .query(&[("from", from), ("to", to), ("isEnterpriseClient", "false")])
            .json(&[text])
            .send()
            .await
            .map_err(|error| AttemptError::retryable(format!("微软翻译请求失败: {error}")))?;

        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            let snippet: String = body.trim().chars().take(ERROR_BODY_LIMIT).collect();
            let message = format!("微软翻译接口返回 HTTP {}: {snippet}", status.as_u16());
            return Err(if status.as_u16() == 429 {
                AttemptError::rate_limited(message)
            } else if status.is_server_error() {
                AttemptError::retryable(message)
            } else {
                AttemptError::fatal(message)
            });
        }

        let body = response
            .text()
            .await
            .map_err(|error| AttemptError::retryable(format!("读取翻译响应失败: {error}")))?;
        let items: Vec<TranslateItem> = serde_json::from_str(&body)
            .map_err(|error| AttemptError::fatal(format!("解析翻译响应失败: {error}")))?;
        let text = items
            .first()
            .and_then(|item| item.translations.first())
            .map(|translation| translation.text.trim())
            .filter(|text| !text.is_empty())
            .ok_or_else(|| AttemptError::fatal("翻译响应缺少译文内容".to_string()))?;
        Ok(text.to_string())
    }
}

/// 一次失败：`message` 给用户看，`retryable`/`backoff` 决定是否再试一次。
struct AttemptError {
    message: String,
    retryable: bool,
    backoff: Duration,
}

impl AttemptError {
    fn fatal(message: String) -> Self {
        Self {
            message,
            retryable: false,
            backoff: RETRY_BACKOFF,
        }
    }

    fn retryable(message: String) -> Self {
        Self {
            message,
            retryable: true,
            backoff: RETRY_BACKOFF,
        }
    }

    fn rate_limited(message: String) -> Self {
        Self {
            message,
            retryable: true,
            backoff: RATE_LIMIT_BACKOFF,
        }
    }
}

/// 应用语言代码 → 微软接口语言代码。
///
/// `zh` 用简体中文；`tl` 归一为 `fil`；空/`auto` 交给服务端自动检测。
fn edge_language(code: &str) -> &str {
    match code.trim() {
        "" | "auto" => "",
        "tl" => "fil",
        "zh" => "zh-Hans",
        other => other,
    }
}

#[derive(Deserialize)]
struct TranslateItem {
    #[serde(default)]
    translations: Vec<TranslationText>,
}

#[derive(Deserialize)]
struct TranslationText {
    #[serde(default)]
    text: String,
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::voice::mock_http::{MockHttpServer, MockResponse};

    fn client_for(server: &MockHttpServer) -> EdgeTranslateClient {
        EdgeTranslateClient::with_endpoint(format!("{}/translate/translatetext", server.base_url()))
            .unwrap()
    }

    fn request(text: &str, source: &str, target: &str) -> TranslateRequest {
        TranslateRequest::new(text, source, target)
    }

    fn response(text: &str) -> String {
        format!(r#"[{{"translations":[{{"text":"{text}"}}]}}]"#)
    }

    #[tokio::test]
    async fn translate_maps_languages_and_returns_trimmed_text() {
        let server = MockHttpServer::start(|_request| {
            MockResponse::json(r#"[{"translations":[{"text":" Hello, world! "}]}]"#)
        })
        .await;
        let client = client_for(&server);

        let text = client
            .translate(&request("你好，世界！", "zh", "en"))
            .await
            .unwrap();
        assert_eq!(text, "Hello, world!", "应去掉译文首尾空白");

        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        let recorded = &requests[0];
        assert_eq!(recorded.method, "POST");
        assert!(
            recorded.path.starts_with("/translate/translatetext?"),
            "请求路径: {}",
            recorded.path
        );
        assert!(recorded.path.contains("from=zh-Hans"), "{}", recorded.path);
        assert!(recorded.path.contains("to=en"), "{}", recorded.path);
        assert!(
            recorded.path.contains("isEnterpriseClient=false"),
            "{}",
            recorded.path
        );
        assert_eq!(
            recorded.body_text(),
            r#"["你好，世界！"]"#,
            "body 必须是单元素字符串数组"
        );
        assert!(
            recorded
                .header("content-type")
                .is_some_and(|value| value.starts_with("application/json")),
            "应发送 JSON"
        );
    }

    #[tokio::test]
    async fn translate_maps_tl_and_auto() {
        let server = MockHttpServer::start(|_request| MockResponse::json(response("ok"))).await;
        let client = client_for(&server);

        client
            .translate(&request(" Kamusta ", "tl", "zh"))
            .await
            .unwrap();
        client
            .translate(&request("hello", "auto", "en"))
            .await
            .unwrap();

        let requests = server.requests();
        assert_eq!(requests.len(), 2);
        assert!(
            requests[0].path.contains("from=fil"),
            "{}",
            requests[0].path
        );
        assert!(
            requests[0].path.contains("to=zh-Hans"),
            "{}",
            requests[0].path
        );
        assert!(
            requests[1].path.contains("from=&"),
            "auto 应留空交给服务端: {}",
            requests[1].path
        );
    }

    #[tokio::test]
    async fn translate_rejects_empty_text_without_request() {
        let server = MockHttpServer::start(|_request| MockResponse::json(response("x"))).await;
        let client = client_for(&server);

        let err = client
            .translate(&request("   ", "zh", "en"))
            .await
            .unwrap_err();
        assert!(format!("{err:#}").contains("翻译请求文本为空"), "{err:#}");
        assert_eq!(server.request_count(), 0);
    }

    #[tokio::test]
    async fn translate_surfaces_4xx_without_retry() {
        let server = MockHttpServer::start(|_request| {
            MockResponse::json(r#"{"error":"bad request"}"#).status(400)
        })
        .await;
        let client = client_for(&server);

        let err = client
            .translate(&request("你好", "zh", "xx"))
            .await
            .unwrap_err();
        let message = format!("{err:#}");
        assert!(message.contains("HTTP 400"), "{message}");
        assert!(message.contains("bad request"), "{message}");
        assert_eq!(server.request_count(), 1, "4xx 不应重试");
    }

    #[tokio::test]
    async fn translate_retries_once_on_server_error() {
        let counter = Arc::new(AtomicUsize::new(0));
        let handler_counter = counter.clone();
        let server = MockHttpServer::start(move |_request| {
            let index = handler_counter.fetch_add(1, Ordering::SeqCst);
            if index == 0 {
                MockResponse::json(r#"{"error":"boom"}"#).status(500)
            } else {
                MockResponse::json(r#"[{"translations":[{"text":"ok"}]}]"#)
            }
        })
        .await;
        let client = client_for(&server);

        let text = client
            .translate(&request("你好", "zh", "en"))
            .await
            .unwrap();
        assert_eq!(text, "ok");
        assert_eq!(server.request_count(), 2, "5xx 应重试一次");
    }

    #[tokio::test]
    async fn translate_reports_malformed_response() {
        let server = MockHttpServer::start(|_request| MockResponse::json("not json")).await;
        let client = client_for(&server);

        let err = client
            .translate(&request("你好", "zh", "en"))
            .await
            .unwrap_err();
        assert!(format!("{err:#}").contains("解析翻译响应失败"), "{err:#}");
    }

    #[tokio::test]
    async fn translate_reports_missing_content() {
        let server = MockHttpServer::start(|_request| MockResponse::json(r#"[{}]"#)).await;
        let client = client_for(&server);

        let err = client
            .translate(&request("你好", "zh", "en"))
            .await
            .unwrap_err();
        assert!(format!("{err:#}").contains("缺少译文内容"), "{err:#}");
    }
}
