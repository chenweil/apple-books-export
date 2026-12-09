//! 图片生成的供应商中立层。
//!
//! 与 `speech::provider` 同一套分工：这里只声明「发什么、收到什么算成功、失败属于哪一类」，
//! 不持有密钥值。密钥名在 [`ImageProvider::api_key_env`] 里给出，值由 CLI 进程环境提供
//! （AppKit 从 Keychain 注入，见 `ImageBackgroundService`）。

use serde::{Deserialize, Serialize};
use std::env;
use std::time::Duration;

/// 分享卡片画布宽度（与 `ShareCardService.canvasSize` 一致）。
pub const CANVAS_WIDTH: u32 = 1200;
/// 分享卡片画布高度（3:4）。
pub const CANVAS_HEIGHT: u32 = 1600;

/// 请求供应商时的固定尺寸。
///
/// 魔搭 API-Inference 对宽、高分别限制在 `[64, 2048]`，实测 1760×2368 直接返回
/// `height must be integer in [64,2048]`。3:4 在该限制下的最大值就是 1536×2048。
/// MiniMax 官方接口没有这条限制，但两条通道统一尺寸后，产物可以互相比对，
/// 分析结果（文字色、蒙层）也能复用同一套画布坐标。
pub const REQUEST_SIZE: &str = "1536x2048";

/// 魔搭访问令牌的环境变量名。
pub const MODELSCOPE_API_KEY_ENV: &str = "MODELSCOPE_API_KEY";
/// MiniMax 图片生成的专用密钥名。
///
/// 不复用语音那条 `MINIMAX_API_KEY`：同一个账号的语音与生图可能开通在不同凭证上，
/// 混用会让「语音能用、生图 401」这种问题看起来像是代码坏了。
pub const MINIMAX_IMAGE_API_KEY_ENV: &str = "MINIMAX_IMAGE_API_KEY";
/// 图片专用密钥缺失时退回的语音密钥名。
pub const MINIMAX_FALLBACK_API_KEY_ENV: &str = "MINIMAX_API_KEY";

/// 一次生成请求的总等待上限。
///
/// 实测两端都在 11–18 秒出图；180 秒给的是排队与限流余量，而不是「等满 5 分钟」。
/// 超时后**不重试**：两个接口都不幂等，重试等于再扣一次额度。
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(180);

/// 魔搭异步任务的轮询间隔。
pub const POLL_INTERVAL: Duration = Duration::from_secs(3);

/// 支持的图片通道。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ImageProvider {
    /// 魔搭 API-Inference（异步任务协议，免费额度走魔粒）。
    ModelScope,
    /// MiniMax 官方开放平台（同步接口，按量计费）。
    MiniMax,
}

impl ImageProvider {
    /// 稳定的机器标识。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ModelScope => "modelscope",
            Self::MiniMax => "minimax",
        }
    }

    /// 解析用户输入；同时接受中文别名，避免要求用户记住英文标识。
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "modelscope" | "魔搭" => Some(Self::ModelScope),
            "minimax" => Some(Self::MiniMax),
            _ => None,
        }
    }

    /// 人类可读名称。
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::ModelScope => "魔搭 API-Inference",
            Self::MiniMax => "MiniMax 开放平台",
        }
    }

    /// 供应商侧的模型 ID。
    pub const fn model_id(self) -> &'static str {
        match self {
            Self::ModelScope => "MiniMax/MiniMax-H3-Image",
            Self::MiniMax => "MiniMax-H3-Image",
        }
    }

    /// 首选密钥环境变量名。
    pub const fn api_key_env(self) -> &'static str {
        match self {
            Self::ModelScope => MODELSCOPE_API_KEY_ENV,
            Self::MiniMax => MINIMAX_IMAGE_API_KEY_ENV,
        }
    }

    /// 首选密钥缺失时允许退回的环境变量名。
    pub const fn fallback_api_key_env(self) -> Option<&'static str> {
        match self {
            Self::ModelScope => None,
            Self::MiniMax => Some(MINIMAX_FALLBACK_API_KEY_ENV),
        }
    }

    /// 读取密钥。只读环境，不回写、不缓存、不进入任何错误值。
    pub fn read_api_key(self) -> Result<String, ProviderError> {
        if let Some(value) = read_env(self.api_key_env()) {
            return Ok(value);
        }
        if let Some(name) = self.fallback_api_key_env() {
            if let Some(value) = read_env(name) {
                return Ok(value);
            }
        }
        Err(ProviderError::MissingApiKey {
            env: self.api_key_env(),
        })
    }
}

fn read_env(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// 背景图的两种用法。
///
/// 两者的差别不在画风，而在**文字压在图上是否安全**：纹理模式生成的是无主体表面，
/// 全图对比度都低；插画模式有明确主体和明暗层次，必须配合安全区采样与蒙层。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ImageMode {
    /// 无主体、无焦点的纹理/色块表面。
    Texture,
    /// 有主体的插画；正文区需要蒙层保证对比度。
    Illustration,
}

impl ImageMode {
    /// 稳定的机器标识。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Texture => "texture",
            Self::Illustration => "illustration",
        }
    }

    /// 解析用户输入。
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "texture" | "纹理" => Some(Self::Texture),
            "illustration" | "插画" => Some(Self::Illustration),
            _ => None,
        }
    }

    /// 人类可读名称。
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Texture => "纹理",
            Self::Illustration => "插画",
        }
    }
}

/// 一次生成请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRequest {
    /// 发给供应商的完整提示词（英文）。
    pub prompt: String,
    /// 用法模式，只影响落库元数据与默认蒙层。
    pub mode: ImageMode,
    /// `宽x高`；默认 [`REQUEST_SIZE`]。
    pub size: String,
}

impl ImageRequest {
    /// 用默认尺寸构造请求。
    pub fn new(prompt: impl Into<String>, mode: ImageMode) -> Self {
        Self {
            prompt: prompt.into(),
            mode,
            size: REQUEST_SIZE.to_string(),
        }
    }
}

/// 供应商返回的一张图。
#[derive(Debug, Clone)]
pub struct GeneratedImage {
    /// 实际使用的通道。
    pub provider: ImageProvider,
    /// 供应商模型 ID。
    pub model: String,
    /// 请求尺寸。
    pub size: String,
    /// 原始图片字节（未缩放）。
    pub bytes: Vec<u8>,
    /// 供应商的提示词增强结果（MiniMax 有，魔搭没有）。
    pub revised_prompt: Option<String>,
    /// 供应商请求 ID，用于对账。
    pub request_id: Option<String>,
    /// 从提交到拿到图片字节的耗时。
    pub elapsed: Duration,
}

/// 供应商失败的分类。
///
/// 分类决定 machine code 与 remediation，也决定「能不能自动重试」：图片生成不是
/// 幂等操作，任何一类失败都不自动重放。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderError {
    /// 环境里没有可用的密钥。
    MissingApiKey { env: &'static str },
    /// 供应商拒绝了当前凭证。
    AuthenticationFailed { env: &'static str },
    /// 触发限流。
    RateLimited { retry_after: Option<u64> },
    /// 额度耗尽（魔粒用完或按量余额不足）。
    QuotaExhausted,
    /// 内容安全拦截：提示词或出图未通过审核。
    ContentRejected { message: String },
    /// 参数或请求被拒绝。
    Rejected { message: String },
    /// 任务被标记为失败。
    TaskFailed { message: String },
    /// 等待超时。
    Timeout { waited_secs: u64 },
    /// 网络层失败。
    Transport,
    /// 响应不符合已接受的合同。
    InvalidResponse,
    /// 图片下载失败。
    Download,
}

impl ProviderError {
    /// 稳定的 Machine JSON 错误码。
    pub const fn machine_code(&self) -> &'static str {
        match self {
            Self::MissingApiKey { .. } | Self::AuthenticationFailed { .. } => "IMAGE_AUTH_FAILED",
            Self::RateLimited { .. } => "IMAGE_RATE_LIMITED",
            Self::QuotaExhausted => "IMAGE_QUOTA_EXHAUSTED",
            Self::ContentRejected { .. } | Self::Rejected { .. } => "IMAGE_REJECTED",
            Self::Timeout { .. } => "IMAGE_TIMEOUT",
            Self::TaskFailed { .. } | Self::Transport | Self::InvalidResponse | Self::Download => {
                "IMAGE_PROVIDER_FAILED"
            }
        }
    }

    /// 短原因码；只进结构化细节，不含秘密。
    pub const fn reason_code(&self) -> &'static str {
        match self {
            Self::MissingApiKey { .. } => "missing_api_key",
            Self::AuthenticationFailed { .. } => "authentication_failed",
            Self::RateLimited { .. } => "rate_limited",
            Self::QuotaExhausted => "quota_exhausted",
            Self::ContentRejected { .. } => "content_rejected",
            Self::Rejected { .. } => "request_rejected",
            Self::TaskFailed { .. } => "task_failed",
            Self::Timeout { .. } => "timeout",
            Self::Transport => "transport_failed",
            Self::InvalidResponse => "invalid_response",
            Self::Download => "download_failed",
        }
    }

    /// 是否属于「请求可能已到达供应商但结果不确定」。
    ///
    /// 这类失败一律不自动重试：供应商可能已经出图并计费。
    pub const fn is_unknown(&self) -> bool {
        matches!(
            self,
            Self::Transport | Self::Timeout { .. } | Self::Download
        )
    }

    /// 给用户的可执行建议。
    pub fn remediation(&self) -> Option<String> {
        match self {
            Self::MissingApiKey { env } => Some(format!(
                "在 Keychain 中保存 {env}，或把它注入 CLI 进程环境后重试。"
            )),
            Self::AuthenticationFailed { env } => Some(format!(
                "{env} 被供应商拒绝：确认令牌未过期、且已绑定已实名的阿里云账号。"
            )),
            Self::RateLimited { retry_after } => Some(match retry_after {
                Some(secs) => format!("供应商要求降速，约 {secs} 秒后再试。"),
                None => "供应商要求降速，稍后单张重试；不要并发批量提交。".to_string(),
            }),
            Self::QuotaExhausted => Some(
                "额度已用完：魔搭看魔粒余额，MiniMax 看按量余额；充值或等额度刷新后重试。"
                    .to_string(),
            ),
            Self::ContentRejected { .. } => Some(
                "内容审核未通过：改写提示词，去掉人物、品牌、真实地名等易触发审核的描述。"
                    .to_string(),
            ),
            Self::Rejected { .. } => {
                Some("供应商拒绝了请求参数：检查尺寸是否为 `宽x高` 且每边不超过 2048。".to_string())
            }
            Self::TaskFailed { .. } => Some("供应商侧生成失败，可稍后重试一次。".to_string()),
            Self::Timeout { waited_secs } => Some(format!(
                "等待 {waited_secs} 秒仍未出图。任务可能仍在供应商侧进行且已计费，不要立即重试。"
            )),
            Self::Transport => Some("网络不可达：检查代理与网络后重试。".to_string()),
            Self::InvalidResponse => {
                Some("供应商返回了无法解析的响应：确认 base URL 未被改动。".to_string())
            }
            Self::Download => Some("图片下载失败：链接 24 小时过期，重新生成一次。".to_string()),
        }
    }
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingApiKey { env } => write!(formatter, "缺少密钥环境变量 {env}"),
            Self::AuthenticationFailed { env } => write!(formatter, "{env} 被供应商拒绝"),
            Self::RateLimited { retry_after } => match retry_after {
                Some(seconds) => write!(formatter, "触发限流（约 {seconds} 秒后重试）"),
                None => write!(formatter, "触发限流"),
            },
            Self::QuotaExhausted => write!(formatter, "额度已用完"),
            Self::ContentRejected { message } => write!(formatter, "内容审核未通过：{message}"),
            Self::Rejected { message } => write!(formatter, "请求被拒绝：{message}"),
            Self::TaskFailed { message } => write!(formatter, "供应商生成失败：{message}"),
            Self::Timeout { waited_secs } => write!(formatter, "等待超时（{waited_secs} 秒）"),
            Self::Transport => write!(formatter, "网络不可达"),
            Self::InvalidResponse => write!(formatter, "供应商响应不符合约定"),
            Self::Download => write!(formatter, "图片下载失败"),
        }
    }
}

impl std::error::Error for ProviderError {}

/// 从供应商错误体里取人类可读消息。
///
/// 魔搭用 `errors.message`，MiniMax 用 `error.message`，两家都可能在顶层放 `message`。
pub fn error_message_from_body(body: &[u8]) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    for pointer in ["/errors/message", "/error/message", "/message"] {
        if let Some(text) = value.pointer(pointer).and_then(|v| v.as_str()) {
            let text = text.trim();
            if !text.is_empty() {
                return Some(text.to_string());
            }
        }
    }
    None
}

/// 把 HTTP 状态码与错误消息映射成分类失败。
pub fn classify_http_status(
    status: u16,
    message: Option<String>,
    env: &'static str,
) -> ProviderError {
    let message = message.unwrap_or_else(|| format!("HTTP {status}"));
    match status {
        401 | 403 => ProviderError::AuthenticationFailed { env },
        402 => ProviderError::QuotaExhausted,
        422 => ProviderError::ContentRejected { message },
        429 => ProviderError::RateLimited { retry_after: None },
        400 => ProviderError::Rejected { message },
        _ => ProviderError::Rejected { message },
    }
}

/// 响应体里出现密钥就是供应商（或链路）出了无法信任的问题：按合同不符拒绝。
pub fn reject_if_secret_leaked(body: &[u8], secret: Option<&str>) -> Result<(), ProviderError> {
    if let Some(secret) = secret.filter(|secret| !secret.is_empty()) {
        if body
            .windows(secret.len())
            .any(|window| window == secret.as_bytes())
        {
            return Err(ProviderError::InvalidResponse);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_parses_english_and_chinese_aliases() {
        assert_eq!(
            ImageProvider::parse("modelscope"),
            Some(ImageProvider::ModelScope)
        );
        assert_eq!(
            ImageProvider::parse("魔搭"),
            Some(ImageProvider::ModelScope)
        );
        assert_eq!(
            ImageProvider::parse(" MiniMax "),
            Some(ImageProvider::MiniMax)
        );
        assert_eq!(ImageProvider::parse("unknown"), None);
    }

    #[test]
    fn minimax_falls_back_to_the_speech_key_name_only_for_minimax() {
        assert_eq!(
            ImageProvider::MiniMax.fallback_api_key_env(),
            Some(MINIMAX_FALLBACK_API_KEY_ENV)
        );
        assert_eq!(ImageProvider::ModelScope.fallback_api_key_env(), None);
    }

    #[test]
    fn request_size_is_three_by_four_and_within_the_modelscope_cap() {
        let (width, height) = REQUEST_SIZE
            .split_once('x')
            .map(|(w, h)| (w.parse::<u32>().unwrap(), h.parse::<u32>().unwrap()))
            .expect("size must be 宽x高");
        assert!(width <= 2048 && height <= 2048, "魔搭每边上限 2048");
        assert_eq!(width * 4, height * 3, "必须是 3:4");
        assert_eq!(CANVAS_WIDTH * 4, CANVAS_HEIGHT * 3);
    }

    #[test]
    fn statuses_map_to_the_classifications_the_ui_expects() {
        assert_eq!(
            classify_http_status(401, None, "MODELSCOPE_API_KEY"),
            ProviderError::AuthenticationFailed {
                env: "MODELSCOPE_API_KEY"
            }
        );
        assert_eq!(
            classify_http_status(402, None, "X"),
            ProviderError::QuotaExhausted
        );
        assert_eq!(
            classify_http_status(429, None, "X"),
            ProviderError::RateLimited { retry_after: None }
        );
        assert!(matches!(
            classify_http_status(400, Some("height must be integer".into()), "X"),
            ProviderError::Rejected { .. }
        ));
    }

    #[test]
    fn unknown_results_are_never_auto_retried() {
        assert!(ProviderError::Transport.is_unknown());
        assert!(ProviderError::Timeout { waited_secs: 180 }.is_unknown());
        assert!(!ProviderError::QuotaExhausted.is_unknown());
        assert!(!ProviderError::Rejected {
            message: "x".into()
        }
        .is_unknown());
    }

    #[test]
    fn error_message_prefers_the_modelscope_envelope() {
        let body = br#"{"errors":{"message":"height must be integer in [64,2048]"}}"#;
        assert_eq!(
            error_message_from_body(body).as_deref(),
            Some("height must be integer in [64,2048]")
        );
        let body = br#"{"error":{"message":"insufficient balance"}}"#;
        assert_eq!(
            error_message_from_body(body).as_deref(),
            Some("insufficient balance")
        );
        assert_eq!(error_message_from_body(b"not json"), None);
    }

    #[test]
    fn a_leaked_secret_is_treated_as_a_contract_violation() {
        assert_eq!(
            reject_if_secret_leaked(b"{\"echo\":\"sk-abc\"}", Some("sk-abc")),
            Err(ProviderError::InvalidResponse)
        );
        assert_eq!(
            reject_if_secret_leaked(b"{\"ok\":true}", Some("sk-abc")),
            Ok(())
        );
    }
}
