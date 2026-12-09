//! 分享卡片背景图的生成与本地库。
//!
//! 分工与语音一致：本模块负责通道、缓存、落盘与可读性分析；密钥值来自进程环境
//! （AppKit 从 Keychain 注入）。两条通道共用 [`provider::REQUEST_SIZE`]，产物统一缩到
//! 画布尺寸后落库，渲染端拿到的永远是 1200×1600。

pub mod analyze;
pub mod catalog;
pub mod machine;
pub mod minimax;
pub mod modelscope;
pub mod prompt;
pub mod provider;

use std::fmt;
use std::time::{Duration, Instant};

pub use analyze::{Analysis, AnalyzeError, MIN_CONTRAST};
pub use catalog::{BackgroundEntry, BackgroundStore, CatalogError};
pub use prompt::StylePreset;
pub use provider::{
    ImageMode, ImageProvider, ImageRequest, ProviderError, CANVAS_HEIGHT, CANVAS_WIDTH,
    REQUEST_SIZE,
};

/// 一次生成请求的参数。
#[derive(Debug, Clone)]
pub struct GenerateOptions<'a> {
    /// 通道。
    pub provider: ImageProvider,
    /// 用法模式。
    pub mode: ImageMode,
    /// 完整提示词（英文）。
    pub prompt: &'a str,
    /// 展示名；缺省时按模式生成。
    pub title: Option<&'a str>,
    /// 覆盖请求尺寸，仅用于联调。
    pub size: Option<&'a str>,
}

/// 生成结果。
#[derive(Debug, Clone)]
pub struct GenerateOutcome {
    /// 落库条目。
    pub entry: BackgroundEntry,
    /// 是否命中缓存（没有发请求、没有计费）。
    pub cached: bool,
    /// 本次耗时；缓存命中时为 0。
    pub elapsed: Duration,
}

/// 生成一条背景。
///
/// 缓存键是「通道 + 模型 + 尺寸 + 模式 + 提示词」的内容哈希。命中且文件仍在时直接返回，
/// 不再请求供应商：两个接口都不幂等，重复请求等于重复计费。
pub async fn generate(
    store: &BackgroundStore,
    options: &GenerateOptions<'_>,
) -> Result<GenerateOutcome, ImageError> {
    let size = options.size.unwrap_or(REQUEST_SIZE).to_string();
    let model = options.provider.model_id().to_string();
    let id = catalog::background_id(
        options.provider,
        &model,
        &size,
        options.mode,
        options.prompt,
    );

    if let Some(entry) = store.get(&id)? {
        if store.has_image(&entry) {
            return Ok(GenerateOutcome {
                entry,
                cached: true,
                elapsed: Duration::ZERO,
            });
        }
    }

    let started = Instant::now();
    let request = ImageRequest {
        prompt: options.prompt.to_string(),
        mode: options.mode,
        size: size.clone(),
    };
    let generated = match options.provider {
        ImageProvider::ModelScope => {
            modelscope::ModelScopeAdapter::from_environment()
                .map_err(|source| ImageError::Provider {
                    provider: options.provider,
                    source,
                })?
                .generate(&request)
                .await
        }
        ImageProvider::MiniMax => {
            minimax::MiniMaxAdapter::from_environment()
                .map_err(|source| ImageError::Provider {
                    provider: options.provider,
                    source,
                })?
                .generate(&request)
                .await
        }
    }
    .map_err(|source| ImageError::Provider {
        provider: options.provider,
        source,
    })?;

    let rgb = analyze::normalize_to_canvas(&generated.bytes)?;
    let analysis = analyze::analyze(&rgb);
    let png = analyze::encode_png(&rgb)?;

    let title = options
        .title
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("{}背景 {}", options.mode.display_name(), &id[..6]));

    let file = catalog::file_name(&id);
    let entry = BackgroundEntry {
        id,
        title,
        provider: options.provider.as_str().to_string(),
        model: generated.model,
        mode: options.mode,
        prompt: options.prompt.to_string(),
        revised_prompt: generated.revised_prompt,
        size: generated.size,
        file,
        created_at: chrono::Utc::now(),
        text_color: catalog::hex_color(analysis.text_color),
        scrim: analysis.scrim,
        min_contrast: analysis.min_contrast,
        request_id: generated.request_id,
    };
    store.insert(entry.clone(), &png)?;

    Ok(GenerateOutcome {
        entry,
        cached: false,
        elapsed: started.elapsed(),
    })
}

/// 对一份 PNG 做安全区分析，不落库、不联网。
pub fn analyze_png(bytes: &[u8]) -> Result<Analysis, ImageError> {
    let rgb = analyze::normalize_to_canvas(bytes)?;
    Ok(analyze::analyze(&rgb))
}

/// 图片生成的错误。
#[derive(Debug)]
pub enum ImageError {
    /// 供应商侧失败。
    Provider {
        /// 出错的通道。
        provider: ImageProvider,
        /// 分类后的原因。
        source: ProviderError,
    },
    /// 本地库不可用。
    Storage(CatalogError),
    /// 图片无法解码或编码。
    Analyze(AnalyzeError),
}

impl fmt::Display for ImageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Provider { provider, source } => {
                write!(
                    formatter,
                    "{} 生成失败（{}）",
                    provider.display_name(),
                    source.reason_code()
                )?;
                if let Some(remediation) = source.remediation() {
                    write!(formatter, "：{remediation}")?;
                }
                Ok(())
            }
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Analyze(AnalyzeError::Decode) => write!(formatter, "图片无法解码"),
            Self::Analyze(AnalyzeError::Encode) => write!(formatter, "图片无法编码"),
        }
    }
}

impl std::error::Error for ImageError {}

impl From<CatalogError> for ImageError {
    fn from(error: CatalogError) -> Self {
        Self::Storage(error)
    }
}

impl From<AnalyzeError> for ImageError {
    fn from(error: AnalyzeError) -> Self {
        Self::Analyze(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn a_cached_entry_short_circuits_before_any_request() {
        let temp = TempDir::new().expect("temp");
        let store = BackgroundStore::from_home(temp.path());
        let prompt = prompt::compose(ImageMode::Texture, StylePreset::Paper, None);
        let id = catalog::background_id(
            ImageProvider::ModelScope,
            ImageProvider::ModelScope.model_id(),
            REQUEST_SIZE,
            ImageMode::Texture,
            &prompt,
        );
        let entry = BackgroundEntry {
            id: id.clone(),
            title: "纸纹".to_string(),
            provider: "modelscope".to_string(),
            model: ImageProvider::ModelScope.model_id().to_string(),
            mode: ImageMode::Texture,
            prompt: prompt.clone(),
            revised_prompt: None,
            size: REQUEST_SIZE.to_string(),
            file: String::new(),
            created_at: chrono::Utc::now(),
            text_color: "#141414".to_string(),
            scrim: 0.0,
            min_contrast: 9.0,
            request_id: None,
        };
        store.insert(entry, b"png").expect("seeded");

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let outcome = runtime
            .block_on(generate(
                &store,
                &GenerateOptions {
                    provider: ImageProvider::ModelScope,
                    mode: ImageMode::Texture,
                    prompt: &prompt,
                    title: None,
                    size: None,
                },
            ))
            .expect("cached");
        assert!(outcome.cached);
        assert_eq!(outcome.entry.id, id);
    }

    #[test]
    fn a_missing_key_fails_before_touching_the_network() {
        // 清掉两种可能的密钥名，确保走的是 MissingApiKey 分支而不是网络分支。
        std::env::remove_var(provider::MODELSCOPE_API_KEY_ENV);
        let error = ImageProvider::ModelScope
            .read_api_key()
            .expect_err("no key");
        assert_eq!(
            error,
            ProviderError::MissingApiKey {
                env: provider::MODELSCOPE_API_KEY_ENV
            }
        );
    }
}
