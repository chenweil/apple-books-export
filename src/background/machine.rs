//! 背景生成的 Machine JSON 收据与错误映射。
//!
//! 复用 [`crate::machine`] 的 envelope；错误额外带 `details`，让 AppKit 不用解析
//! message 就能知道是哪条通道、哪一类失败、要不要提示用户换凭证。

use crate::background::{
    BackgroundEntry, CatalogError, GenerateOutcome, ImageError, ImageProvider, ProviderError,
};
use crate::machine::MachineError;
use serde::Serialize;
use serde_json::json;

/// 生成命令的成功响应。
#[derive(Debug, Serialize)]
pub struct BackgroundGenerateResponse {
    /// 与现有 Machine JSON 协议一致的 schema 版本。
    pub schema_version: u32,
    /// 结构化收据。
    pub receipt: BackgroundReceipt,
}

/// 生成收据。
#[derive(Debug, Serialize)]
pub struct BackgroundReceipt {
    /// 操作名。
    pub operation: &'static str,
    /// 背景条目。
    pub background: BackgroundDto,
    /// 是否命中缓存（命中时没有请求供应商，也没有计费）。
    pub cached: bool,
    /// 本次耗时毫秒；缓存命中为 0。
    pub elapsed_ms: u64,
    /// 背景库根目录。
    pub store_root: String,
}

/// 一条背景的机器表示。
#[derive(Debug, Serialize)]
pub struct BackgroundDto {
    /// 内容寻址 ID。
    pub id: String,
    /// 展示名。
    pub title: String,
    /// 通道。
    pub provider: String,
    /// 模型。
    pub model: String,
    /// 用法模式。
    pub mode: String,
    /// 提示词。
    pub prompt: String,
    /// 提示词增强结果。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revised_prompt: Option<String>,
    /// 请求尺寸。
    pub size: String,
    /// 图片绝对路径。
    pub path: String,
    /// 创建时间（RFC 3339）。
    pub created_at: String,
    /// 建议文字色。
    pub text_color: String,
    /// 建议蒙层不透明度。
    pub scrim: f32,
    /// 最差安全区对比度。
    pub min_contrast: f32,
    /// 是否达到 4.5 阈值。
    pub meets_contract: bool,
    /// 供应商请求 ID。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

impl BackgroundDto {
    /// 由条目与绝对路径构造。
    pub fn new(entry: &BackgroundEntry, path: std::path::PathBuf) -> Self {
        Self {
            id: entry.id.clone(),
            title: entry.title.clone(),
            provider: entry.provider.clone(),
            model: entry.model.clone(),
            mode: entry.mode.as_str().to_string(),
            prompt: entry.prompt.clone(),
            revised_prompt: entry.revised_prompt.clone(),
            size: entry.size.clone(),
            path: path.display().to_string(),
            created_at: entry
                .created_at
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            text_color: entry.text_color.clone(),
            scrim: entry.scrim,
            min_contrast: entry.min_contrast,
            meets_contract: entry.meets_contract(),
            request_id: entry.request_id.clone(),
        }
    }
}

/// 单条背景操作（`rename`/`delete`/`reanalyze`）的响应。
///
/// 与 `generate` 用同一个信封形状：`schema_version` + `receipt`。三个命令原本直接输出
/// `BackgroundDto`，会让 AppKit 出现两套解析路径。
#[derive(Debug, Serialize)]
pub struct BackgroundEntryResponse {
    /// schema 版本。
    pub schema_version: u32,
    /// 结构化收据。
    pub receipt: BackgroundEntryReceipt,
}

/// 单条背景操作的收据。
#[derive(Debug, Serialize)]
pub struct BackgroundEntryReceipt {
    /// 操作名：`background_rename`、`background_delete`、`background_reanalyze`。
    pub operation: &'static str,
    /// 操作后的条目。
    pub background: BackgroundDto,
}

impl BackgroundEntryResponse {
    /// 由操作名、条目与图片路径构造。
    pub fn new(operation: &'static str, entry: &BackgroundEntry, path: std::path::PathBuf) -> Self {
        Self {
            schema_version: crate::machine::SCHEMA_VERSION,
            receipt: BackgroundEntryReceipt {
                operation,
                background: BackgroundDto::new(entry, path),
            },
        }
    }
}

/// `background list` 的响应。
#[derive(Debug, Serialize)]
pub struct BackgroundListResponse {
    /// schema 版本。
    pub schema_version: u32,
    /// 背景列表，按创建时间倒序。
    pub backgrounds: Vec<BackgroundDto>,
    /// 背景库根目录。
    pub store_root: String,
}

/// `background analyze` 的响应。
#[derive(Debug, Serialize)]
pub struct BackgroundAnalyzeResponse {
    /// schema 版本。
    pub schema_version: u32,
    /// 建议文字色。
    pub text_color: String,
    /// 建议蒙层不透明度。
    pub scrim: f32,
    /// 最差安全区对比度。
    pub min_contrast: f32,
    /// 是否达到 4.5 阈值。
    pub meets_contract: bool,
    /// 每个安全区的最差对比度。
    pub regions: Vec<RegionDto>,
}

/// 单个安全区的结果。
#[derive(Debug, Serialize)]
pub struct RegionDto {
    /// 区域名。
    pub name: String,
    /// 最差对比度。
    pub min_contrast: f32,
}

/// 生成收据。
pub fn generate_response(
    outcome: &GenerateOutcome,
    store_root: &std::path::Path,
) -> BackgroundGenerateResponse {
    BackgroundGenerateResponse {
        schema_version: crate::machine::SCHEMA_VERSION,
        receipt: BackgroundReceipt {
            operation: "background_generate",
            background: BackgroundDto::new(&outcome.entry, store_root.join(&outcome.entry.file)),
            cached: outcome.cached,
            elapsed_ms: outcome.elapsed.as_millis() as u64,
            store_root: store_root.display().to_string(),
        },
    }
}

/// 错误映射。
pub fn error_response(error: &ImageError) -> MachineError {
    match error {
        ImageError::Provider { provider, source } => provider_error(*provider, source),
        ImageError::Storage(storage) => storage_error(storage),
        ImageError::Analyze(_) => MachineError {
            code: "IMAGE_INVALID_PAYLOAD",
            message: error.to_string(),
            remediation: Some(
                "换一张 PNG 重试；生成物由供应商返回，无法解码说明响应被截断。".to_string(),
            ),
            details: None,
        },
    }
}

fn provider_error(provider: ImageProvider, error: &ProviderError) -> MachineError {
    let mut machine = MachineError {
        code: error.machine_code(),
        message: error.to_string(),
        remediation: error.remediation(),
        details: None,
    };
    machine = machine.with_details(json!({
        "provider": provider.as_str(),
        "reason": error.reason_code(),
        "unknown_result": error.is_unknown(),
        "api_key_env": provider.api_key_env(),
    }));
    machine
}

fn storage_error(error: &CatalogError) -> MachineError {
    match error {
        CatalogError::NotFound { id } => MachineError {
            code: "IMAGE_BACKGROUND_NOT_FOUND",
            message: format!("找不到背景 {id}。"),
            remediation: Some(
                "运行 `apple-books-exporter background list` 查看现有 ID。".to_string(),
            ),
            details: Some(json!({ "id": id })),
        },
        CatalogError::Unavailable { path, message } => MachineError {
            code: "IMAGE_STORE_UNAVAILABLE",
            message: format!("背景库不可用：{path}（{message}）"),
            remediation: Some(
                "确认 ~/Library/Application Support/books-exporter/backgrounds 可读可写。"
                    .to_string(),
            ),
            details: Some(json!({ "path": path })),
        },
        CatalogError::Corrupt { message } => MachineError {
            code: "IMAGE_STORE_CORRUPT",
            message: format!("背景索引损坏：{message}"),
            remediation: Some("删除 index.json 后重新生成；PNG 文件不会因此丢失。".to_string()),
            details: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::background::provider::MODELSCOPE_API_KEY_ENV;

    #[test]
    fn a_missing_key_carries_the_variable_name_and_no_secret() {
        let error = ImageError::Provider {
            provider: ImageProvider::ModelScope,
            source: ProviderError::MissingApiKey {
                env: MODELSCOPE_API_KEY_ENV,
            },
        };
        let machine = error_response(&error);
        assert_eq!(machine.code, "IMAGE_AUTH_FAILED");
        assert_eq!(
            machine.details.as_ref().unwrap()["provider"],
            json!("modelscope")
        );
        assert_eq!(
            machine.details.as_ref().unwrap()["api_key_env"],
            json!(MODELSCOPE_API_KEY_ENV)
        );
        assert!(!machine.message.contains("ms-"), "消息里不能出现令牌");
    }

    #[test]
    fn a_timeout_is_marked_as_an_unknown_result() {
        let error = ImageError::Provider {
            provider: ImageProvider::MiniMax,
            source: ProviderError::Timeout { waited_secs: 180 },
        };
        let machine = error_response(&error);
        assert_eq!(machine.code, "IMAGE_TIMEOUT");
        assert_eq!(
            machine.details.as_ref().unwrap()["unknown_result"],
            json!(true)
        );
    }

    #[test]
    fn a_quota_exhaustion_is_actionable() {
        let error = ImageError::Provider {
            provider: ImageProvider::ModelScope,
            source: ProviderError::QuotaExhausted,
        };
        let machine = error_response(&error);
        assert_eq!(machine.code, "IMAGE_QUOTA_EXHAUSTED");
        assert!(machine.remediation.unwrap().contains("魔粒"));
    }
}
