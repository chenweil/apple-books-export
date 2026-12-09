//! MiniMax 开放平台的图片生成适配器。
//!
//! 与魔搭相反，这里是**同步**接口：`POST /v1/images/generations` 直接返回图片 URL。
//! 官方说明服务端最长等待 600 秒，且**不支持幂等**——客户端超时后服务端仍会完成生成
//! 并计费，重试就是再扣一次。因此本适配器只发一次请求，失败原样上报。
//!
//! 与魔搭共用同一份请求尺寸（见 `provider::REQUEST_SIZE`），产物才能互相比较。

use crate::background::provider::{
    classify_http_status, error_message_from_body, reject_if_secret_leaked, GeneratedImage,
    ImageProvider, ImageRequest, ProviderError,
};
use serde::Deserialize;
use std::env;
use std::time::{Duration, Instant};

/// 默认服务地址（国内版）。
pub const DEFAULT_BASE_URL: &str = "https://api.minimax.cn";
/// 与语音共用的地址覆盖变量。
pub const BASE_URL_ENV: &str = "MINIMAX_API_BASE_URL";

const GENERATE_PATH: &str = "/v1/images/generations";

/// 同步接口的服务端等待上限，客户端留出余量。
const REQUEST_TIMEOUT: Duration = Duration::from_secs(300);

/// 一张成功出图。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MiniMaxImage {
    /// 图片链接，24 小时有效。
    pub url: Option<String>,
    /// 实际尺寸。
    pub size: Option<String>,
    /// 提示词增强后的结果。
    pub revised_prompt: Option<String>,
    /// 单张失败信息。
    pub error: Option<MiniMaxImageError>,
}

/// 单张失败。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MiniMaxImageError {
    /// 错误码。
    pub code: Option<String>,
    /// 错误消息。
    pub message: Option<String>,
}

/// 生成响应。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MiniMaxResponse {
    /// 图片列表，长度等于请求的 `n`。
    #[serde(default)]
    pub data: Vec<MiniMaxImage>,
    /// 请求 ID。
    pub request_id: Option<String>,
}

/// MiniMax 通道。
pub struct MiniMaxAdapter {
    client: reqwest::Client,
    download_client: reqwest::Client,
    base_url: String,
    /// 只在显式把地址覆盖成 `http://` 时放行明文下载（本地联调与测试用）。
    ///
    /// 生产地址是 https，图片 URL 也必须是 https；否则一段被篡改的响应就能把文件系统
    /// 指向任意明文地址。
    allow_plain_http: bool,
}

impl MiniMaxAdapter {
    /// 用显式地址构造。
    pub fn new(base_url: impl Into<String>) -> Result<Self, ProviderError> {
        let base_url = base_url.into().trim_end_matches('/').to_string();
        if base_url.is_empty() {
            return Err(ProviderError::Transport);
        }
        // 强制 rustls：macOS 的 Secure Transport 对本项目要访问的证书链报
        // `bad certificate format`（-9808），而 curl / Python 用各自的信任库都能通。
        let client = reqwest::Client::builder()
            .use_rustls_tls()
            .timeout(REQUEST_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| ProviderError::Transport)?;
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

    /// 发起一次同步生成并下载图片。
    pub async fn generate(&self, request: &ImageRequest) -> Result<GeneratedImage, ProviderError> {
        let started = Instant::now();
        let api_key = ImageProvider::MiniMax.read_api_key()?;
        let url = format!("{}{}", self.base_url, GENERATE_PATH);
        let payload = serde_json::json!({
            "model": ImageProvider::MiniMax.model_id(),
            "prompt": request.prompt,
            "size": request.size,
            "n": 1,
            "response_format": "url",
            "output_format": "png",
        });
        let response = self
            .client
            .post(url)
            .header("Authorization", format!("Bearer {api_key}"))
            .header("Content-Type", "application/json")
            .json(&payload)
            .send()
            .await
            .map_err(|_| ProviderError::Transport)?;
        let status = response.status().as_u16();
        let body = response
            .bytes()
            .await
            .map_err(|_| ProviderError::Transport)?;
        reject_if_secret_leaked(&body, Some(api_key.as_str()))?;
        let parsed = parse_generate_response(status, &body)?;
        let image_url = parsed
            .data
            .first()
            .and_then(|image| image.url.clone())
            .ok_or(ProviderError::InvalidResponse)?;
        let bytes = self.download(&image_url).await?;
        Ok(GeneratedImage {
            provider: ImageProvider::MiniMax,
            model: ImageProvider::MiniMax.model_id().to_string(),
            size: parsed
                .data
                .first()
                .and_then(|image| image.size.clone())
                .unwrap_or_else(|| request.size.clone()),
            bytes,
            revised_prompt: parsed
                .data
                .first()
                .and_then(|image| image.revised_prompt.clone()),
            request_id: parsed.request_id,
            elapsed: started.elapsed(),
        })
    }

    /// 图片 URL 是否可下载。默认只接受 https。
    fn is_downloadable(&self, url: &str) -> bool {
        url.starts_with("https://") || (self.allow_plain_http && url.starts_with("http://"))
    }

    async fn download(&self, url: &str) -> Result<Vec<u8>, ProviderError> {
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

/// 解析同步生成响应。
///
/// 只要有一张成功就是 200，所以必须逐项检查 `data[].error`：把带错误的项当成功，
/// 会在落库阶段变成「文件不存在」这种更难查的问题。
pub fn parse_generate_response(status: u16, body: &[u8]) -> Result<MiniMaxResponse, ProviderError> {
    if !(200..300).contains(&status) {
        let message = error_message_from_body(body);
        if status == 402 {
            return Err(ProviderError::QuotaExhausted);
        }
        if status == 429 {
            return Err(ProviderError::RateLimited { retry_after: None });
        }
        return Err(classify_http_status(
            status,
            message,
            ImageProvider::MiniMax.api_key_env(),
        ));
    }
    let parsed: MiniMaxResponse =
        serde_json::from_slice(body).map_err(|_| ProviderError::InvalidResponse)?;
    if parsed.data.is_empty() {
        return Err(ProviderError::InvalidResponse);
    }
    if let Some(error) = parsed.data[0].error.as_ref() {
        let message = error
            .message
            .clone()
            .unwrap_or_else(|| "output image failed".to_string());
        // 1026/1027 是内容安全，其余按请求被拒处理。
        return Err(match error.code.as_deref() {
            Some("1026") | Some("1027") => ProviderError::ContentRejected { message },
            _ => ProviderError::Rejected { message },
        });
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_successful_response_exposes_url_size_and_revised_prompt() {
        let body = br#"{"created":1,"data":[{"url":"https://x/a.png","size":"1536x2048","revised_prompt":"enhanced"}],"output_format":"png","request_id":"r1"}"#;
        let parsed = parse_generate_response(200, body).expect("parsed");
        assert_eq!(parsed.request_id.as_deref(), Some("r1"));
        assert_eq!(parsed.data[0].url.as_deref(), Some("https://x/a.png"));
        assert_eq!(parsed.data[0].size.as_deref(), Some("1536x2048"));
        assert_eq!(parsed.data[0].revised_prompt.as_deref(), Some("enhanced"));
    }

    #[test]
    fn insufficient_balance_is_reported_as_quota_exhausted() {
        let body = br#"{"error":{"message":"insufficient balance (1008)"}}"#;
        assert_eq!(
            parse_generate_response(402, body),
            Err(ProviderError::QuotaExhausted)
        );
    }

    #[test]
    fn a_content_safety_rejection_is_not_reported_as_a_generic_failure() {
        let body = br#"{"created":1,"data":[{"error":{"code":"1027","message":"output image failed content safety check"}}]}"#;
        assert!(matches!(
            parse_generate_response(200, body),
            Err(ProviderError::ContentRejected { .. })
        ));
    }

    #[test]
    fn an_empty_data_array_is_a_contract_violation() {
        assert_eq!(
            parse_generate_response(200, br#"{"data":[]}"#),
            Err(ProviderError::InvalidResponse)
        );
    }

    #[test]
    fn unauthorized_names_the_minimax_image_variable() {
        assert_eq!(
            parse_generate_response(401, br#"{"error":{"message":"invalid api key"}}"#),
            Err(ProviderError::AuthenticationFailed {
                env: "MINIMAX_IMAGE_API_KEY"
            })
        );
    }
}
