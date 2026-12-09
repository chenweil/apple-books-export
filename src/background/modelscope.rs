//! 魔搭 API-Inference 的图片生成适配器。
//!
//! 协议与 OpenAI 的同步图片接口不兼容，是**异步任务**：
//!
//! 1. `POST /v1/images/generations`，请求头带 `X-ModelScope-Async-Mode: true`，
//!    响应只有 `{task_id, task_status}`，没有任何图片字段；
//! 2. 轮询 `GET /v1/tasks/{task_id}`，**必须**带 `X-ModelScope-Task-Type: image_generation`
//!    （不带会返回 `task not found`）；
//! 3. `SUCCEED` 后 `output_images` 里是图片 URL，**24 小时过期**，必须立刻下载。
//!
//! 实测（2026-12）：提交 0.5s 内返回，出图 11–18s，`size` 每边上限 2048。
//! 接口只认 `model` / `prompt` / `size`；`n`、`negative_prompt`、`response_format`
//! 传了不报错也不生效，所以这里不发送它们。

use crate::background::provider::{
    classify_http_status, error_message_from_body, reject_if_secret_leaked, GeneratedImage,
    ImageProvider, ImageRequest, ProviderError, DEFAULT_TIMEOUT, POLL_INTERVAL,
};
use serde::Deserialize;
use std::env;
use std::time::{Duration, Instant};

/// 默认服务地址。
pub const DEFAULT_BASE_URL: &str = "https://api-inference.modelscope.cn";
/// 受控的地址覆盖（仅用于本地联调与测试）。
pub const BASE_URL_ENV: &str = "MODELSCOPE_API_BASE_URL";

const SUBMIT_PATH: &str = "/v1/images/generations";
const TASK_PATH: &str = "/v1/tasks/";
const TASK_TYPE: &str = "image_generation";

/// 提交任务的响应。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SubmitReceipt {
    /// 任务 ID。
    pub task_id: String,
}

/// 任务状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskState {
    /// 仍在排队或生成中。
    Pending,
    /// 成功，附图片 URL 列表。
    Succeeded(Vec<String>),
    /// 失败，附原因。
    Failed(String),
}

/// 魔搭通道。
pub struct ModelScopeAdapter {
    client: reqwest::Client,
    download_client: reqwest::Client,
    base_url: String,
    /// 只在显式把地址覆盖成 `http://` 时放行明文下载（本地联调与测试用）。
    ///
    /// 生产地址是 https，图片 URL 也必须是 https；否则一段被篡改的响应就能把文件系统
    /// 指向任意明文地址。
    allow_plain_http: bool,
}

impl ModelScopeAdapter {
    /// 用显式地址构造；地址为空即视为配置错误。
    pub fn new(base_url: impl Into<String>) -> Result<Self, ProviderError> {
        let base_url = base_url.into().trim_end_matches('/').to_string();
        if base_url.is_empty() {
            return Err(ProviderError::Transport);
        }
        // 强制 rustls：macOS 的 Secure Transport 对本项目要访问的证书链报
        // `bad certificate format`（-9808），而 curl / Python 用各自的信任库都能通。
        let client = reqwest::Client::builder()
            .use_rustls_tls()
            .timeout(DEFAULT_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| ProviderError::Transport)?;
        // 图片 URL 在对象存储上，通常要跟一次跳转，所以下载用单独的客户端。
        let download_client = reqwest::Client::builder()
            .use_rustls_tls()
            .timeout(Duration::from_secs(120))
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .map_err(|_| ProviderError::Transport)?;
        Ok(Self {
            client,
            download_client,
            allow_plain_http: base_url.starts_with("http://"),
            base_url,
        })
    }

    /// 使用官方地址；仅当存在受控覆盖时改走别的地址。
    pub fn from_environment() -> Result<Self, ProviderError> {
        let base_url = env::var(BASE_URL_ENV)
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_BASE_URL.to_string());
        Self::new(base_url)
    }

    /// 提交一次生成并等到图片字节。
    pub async fn generate(&self, request: &ImageRequest) -> Result<GeneratedImage, ProviderError> {
        let started = Instant::now();
        let api_key = ImageProvider::ModelScope.read_api_key()?;
        let task_id = self.submit(&api_key, request).await?;
        let urls = self.wait_for_task(&api_key, &task_id).await?;
        let url = urls.first().ok_or(ProviderError::InvalidResponse)?;
        let bytes = self.download(url).await?;
        Ok(GeneratedImage {
            provider: ImageProvider::ModelScope,
            model: ImageProvider::ModelScope.model_id().to_string(),
            size: request.size.clone(),
            bytes,
            revised_prompt: None,
            request_id: Some(task_id),
            elapsed: started.elapsed(),
        })
    }

    async fn submit(&self, api_key: &str, request: &ImageRequest) -> Result<String, ProviderError> {
        let url = format!("{}{}", self.base_url, SUBMIT_PATH);
        let payload = serde_json::json!({
            "model": ImageProvider::ModelScope.model_id(),
            "prompt": request.prompt,
            "size": request.size,
        });
        let response = self
            .client
            .post(url)
            .header("Authorization", format!("Bearer {api_key}"))
            .header("Content-Type", "application/json")
            .header("X-ModelScope-Async-Mode", "true")
            .json(&payload)
            .send()
            .await
            .map_err(|_| ProviderError::Transport)?;
        let status = response.status().as_u16();
        let body = response
            .bytes()
            .await
            .map_err(|_| ProviderError::Transport)?;
        reject_if_secret_leaked(&body, Some(api_key))?;
        parse_submit_response(status, &body).map(|receipt| receipt.task_id)
    }

    async fn wait_for_task(
        &self,
        api_key: &str,
        task_id: &str,
    ) -> Result<Vec<String>, ProviderError> {
        let deadline = Instant::now() + DEFAULT_TIMEOUT;
        let url = format!("{}{}{}", self.base_url, TASK_PATH, task_id);
        loop {
            if Instant::now() >= deadline {
                return Err(ProviderError::Timeout {
                    waited_secs: DEFAULT_TIMEOUT.as_secs(),
                });
            }
            tokio::time::sleep(POLL_INTERVAL).await;
            let response = self
                .client
                .get(&url)
                .header("Authorization", format!("Bearer {api_key}"))
                .header("X-ModelScope-Task-Type", TASK_TYPE)
                .send()
                .await
                .map_err(|_| ProviderError::Transport)?;
            let status = response.status().as_u16();
            let body = response
                .bytes()
                .await
                .map_err(|_| ProviderError::Transport)?;
            reject_if_secret_leaked(&body, Some(api_key))?;
            match parse_task_response(status, &body)? {
                TaskState::Pending => continue,
                TaskState::Succeeded(urls) => return Ok(urls),
                TaskState::Failed(message) => return Err(ProviderError::TaskFailed { message }),
            }
        }
    }

    /// 图片 URL 是否可下载。默认只接受 https。
    fn is_downloadable(&self, url: &str) -> bool {
        url.starts_with("https://") || (self.allow_plain_http && url.starts_with("http://"))
    }

    async fn download(&self, url: &str) -> Result<Vec<u8>, ProviderError> {
        // 只接受 https：URL 来自供应商响应，仍按不可信输入处理。
        if !self.is_downloadable(url) {
            return Err(ProviderError::InvalidResponse);
        }
        let response = self
            .download_client
            .get(url)
            .send()
            .await
            .map_err(|_| ProviderError::Download)?;
        if !response.status().is_success() {
            return Err(ProviderError::Download);
        }
        response
            .bytes()
            .await
            .map(|bytes| bytes.to_vec())
            .map_err(|_| ProviderError::Download)
    }
}

/// 解析提交响应。
pub fn parse_submit_response(status: u16, body: &[u8]) -> Result<SubmitReceipt, ProviderError> {
    if !(200..300).contains(&status) {
        return Err(classify_http_status(
            status,
            error_message_from_body(body),
            ImageProvider::ModelScope.api_key_env(),
        ));
    }
    serde_json::from_slice(body).map_err(|_| ProviderError::InvalidResponse)
}

/// 解析任务轮询响应。
pub fn parse_task_response(status: u16, body: &[u8]) -> Result<TaskState, ProviderError> {
    if !(200..300).contains(&status) {
        return Err(classify_http_status(
            status,
            error_message_from_body(body),
            ImageProvider::ModelScope.api_key_env(),
        ));
    }
    let value: serde_json::Value =
        serde_json::from_slice(body).map_err(|_| ProviderError::InvalidResponse)?;
    let state = value
        .get("task_status")
        .and_then(|v| v.as_str())
        .ok_or(ProviderError::InvalidResponse)?;
    match state {
        "SUCCEED" => {
            let urls = value
                .get("output_images")
                .and_then(|v| v.as_array())
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if urls.is_empty() {
                return Err(ProviderError::InvalidResponse);
            }
            Ok(TaskState::Succeeded(urls))
        }
        "FAILED" | "FAIL" | "CANCELED" | "TIMEOUT" => {
            let message = error_message_from_body(body)
                .or_else(|| {
                    value
                        .get("task_status")
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                })
                .unwrap_or_else(|| "task failed".to_string());
            Ok(TaskState::Failed(message))
        }
        _ => Ok(TaskState::Pending),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submit_response_yields_the_task_id() {
        let receipt = parse_submit_response(
            200,
            br#"{"task_status":"SUCCEED","task_id":"eb1bab9d","request_id":"r1"}"#,
        )
        .expect("submitted");
        assert_eq!(receipt.task_id, "eb1bab9d");
    }

    #[test]
    fn a_rejected_size_surfaces_as_a_rejection_not_a_transport_error() {
        let error = parse_submit_response(
            400,
            br#"{"errors":{"message":"height must be integer in [64,2048]"}}"#,
        )
        .expect_err("must fail");
        match error {
            ProviderError::Rejected { message } => {
                assert!(message.contains("[64,2048]"));
            }
            other => panic!("unexpected classification: {other:?}"),
        }
    }

    #[test]
    fn unauthorized_is_an_auth_failure_naming_the_modelscope_variable() {
        assert_eq!(
            parse_submit_response(401, br#"{"errors":{"message":"Authentication failed"}}"#),
            Err(ProviderError::AuthenticationFailed {
                env: "MODELSCOPE_API_KEY"
            })
        );
    }

    #[test]
    fn task_states_are_classified() {
        assert_eq!(
            parse_task_response(200, br#"{"task_status":"PENDING"}"#),
            Ok(TaskState::Pending)
        );
        assert_eq!(
            parse_task_response(
                200,
                br#"{"task_status":"SUCCEED","output_images":["https://example.com/a.png"]}"#
            ),
            Ok(TaskState::Succeeded(vec![
                "https://example.com/a.png".to_string()
            ]))
        );
        assert!(matches!(
            parse_task_response(200, br#"{"task_status":"FAILED","message":"boom"}"#),
            Ok(TaskState::Failed(message)) if message == "boom"
        ));
    }

    #[test]
    fn success_without_images_is_a_contract_violation() {
        assert_eq!(
            parse_task_response(200, br#"{"task_status":"SUCCEED","output_images":[]}"#),
            Err(ProviderError::InvalidResponse)
        );
    }

    #[test]
    fn an_empty_base_url_is_rejected() {
        assert_eq!(
            ModelScopeAdapter::new("").err(),
            Some(ProviderError::Transport)
        );
    }
}
