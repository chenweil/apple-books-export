//! Annotation Speech 领域（ADR 0007）。
//!
//! 本模块拥有 Voice Profile、Voice Catalog 与非秘密本地 Speech 状态。
//! Profile 命令只读取注入的目录来源；真实网络请求只由显式的 speech voices
//! use case 发起。

pub mod audio;
pub mod cache;
pub mod catalog;
pub mod clip;
pub mod export;
pub mod fishaudio;
pub mod generate;
pub mod machine;
pub mod minimax;
pub mod play;
pub mod profile;
pub mod provider;
pub mod rehydrate;
pub mod senseaudio;
pub mod store;
pub mod text;

pub use audio::{decode_audio_hex, inspect_mp3, validate_audio, AudioDecodeError, AudioFacts};
pub use cache::{
    is_valid_clip_id, usable_cache_budget, AttemptPruneReport, AttemptRecord, AttemptStatus,
    BudgetMaintenanceReport, CacheClearReport, CacheStatusEntry, CacheStatusReport, ClipCache,
    ClipCacheError, ClipCacheStatus, ClipLock, ClipLockError, ClipState, ClipUseGuard, ClipUseKind,
    ClipUseSkip, ClipVersionMetadata, HistoryClearReport, ReadyClip,
    ATTEMPT_HISTORY_RETENTION_DAYS, ATTEMPT_SCHEMA_VERSION, CACHE_SAFETY_MARGIN_BYTES,
    CLIP_LOCK_TIMEOUT, CLIP_STATE_SCHEMA_VERSION, CLIP_VERSION_SCHEMA_VERSION,
    DEFAULT_CACHE_BUDGET_BYTES, MIN_FREE_BYTES_ENV,
};
pub use catalog::{
    CatalogAvailability, CatalogSourceType, CatalogVoice, NoCatalogSource, UnverifiedReason,
    VoiceCatalog, VoiceCatalogSource, VoiceVerification, CATALOG_FRESHNESS_HOURS,
};
pub use clip::{
    clip_id, select_speech_content, ClipFingerprint, SpeechContentError, SpeechContentKind,
    SpeechContentSelection, FINGERPRINT_VERSION,
};
pub use export::{
    export_clip, locator_candidates, locator_path, record_export_locator, resolve_contained_path,
    resolve_export_links, ExportError, ExportLinkReport, ExportLocatorCandidate, ExportOutcome,
    ExportRequest, ExportedClipRecord, ExportedContentRecord, ResolvedAudioLink,
    SpeechExportManifest, AUDIO_SUBDIRECTORY, EXPORT_LOCATOR_SCHEMA_VERSION, SHORT_FINGERPRINT_LEN,
    SPEECH_EXPORT_MANIFEST_SCHEMA_VERSION,
};
pub use fishaudio::{
    FishAudioClient, FishAudioSynthesisRequest, FISH_API_BASE_URL_ENV, FISH_DEFAULT_BASE_URL,
};
pub use generate::{
    generate_clip, normalize_recorded_failure_code, to_adapter_request, GenerateOutcome,
    GenerationError, GenerationInput, GenerationOverrides, GenerationRequest, SpeechClipSource,
    SpeechSynthesisOutcome, SpeechSynthesisRequest,
};
pub use machine::{
    is_stable_speech_error_code, CustomVoiceDto, CustomVoiceReceipt, CustomVoiceResponse,
    SpeechCacheClearReceipt, SpeechCacheClearResponse, SpeechCacheStatusReceipt,
    SpeechCacheStatusResponse, SpeechGenerateReceipt, SpeechGenerateResponse,
    SpeechHistoryClearReceipt, SpeechHistoryClearResponse, SpeechPlayReceipt, SpeechPlayResponse,
    SpeechProfileDto, SpeechProfileResponse, VoiceCatalogReceipt, VoiceCatalogResponse,
    VoiceCatalogVoiceDto, STABLE_SPEECH_ERROR_CODES,
};
pub use minimax::{
    classify_base_resp as classify_minimax_base_resp, MinimaxClient, MinimaxSynthesisRequest,
    MINIMAX_API_BASE_URL_ENV, MINIMAX_DEFAULT_BASE_URL,
};
pub use play::{
    play_clip, AfplayPlayer, AudioPlayer, NeverPlayer, PlayError, PlayMode, PlayOutcome,
    PlayRequest, PlaybackSource,
};
pub use profile::{
    resolve_generation_profile, AudioSettings, Hundredths, ProfileDraft, ProfileError,
    ProfileErrorReason, ProfileVerification, VerificationStatus, VoiceProfile, DEFAULT_API_KEY_ENV,
    DEFAULT_API_KEY_ENV_FISH, DEFAULT_API_KEY_ENV_MINIMAX,
    DEFAULT_API_KEY_ENV_MINIMAX_SUBSCRIPTION, DEFAULT_MODEL, DEFAULT_MODEL_FISH, DEFAULT_VOICE_ID,
    DEFAULT_VOICE_ID_FISH, FISH_PROVIDER, MINIMAX_PROVIDER, SENSEAUDIO_PROVIDER,
};
pub use provider::load_or_refresh_voice_catalog;
pub use provider::{
    CachedVoiceCatalogSource, CredentialKind, ProviderError, SpeechProvider, SynthesisResponse,
    VoiceCatalogError, VoiceCatalogOutcome, VoiceLookup, SUPPORTED_PROVIDERS,
};
pub use rehydrate::{
    find_verified_exported_clip, ExportCandidateOrigin, ExportLookup, ExportRejection,
    ExportedBookIdentity, ExportedClipQuery, VerifiedExportedClip,
};
pub use senseaudio::{
    SenseAudioClient, SynthesisRequest, SENSEAUDIO_API_BASE_URL_ENV, SENSEAUDIO_DEFAULT_BASE_URL,
};
pub use store::{
    SpeechConfig, SpeechStore, SpeechStoreError, CUSTOM_VOICE_SCHEMA_VERSION,
    SPEECH_CONFIG_SCHEMA_VERSION, VOICE_CATALOG_SCHEMA_VERSION,
};
pub use text::{
    escape_provider_control_markup, estimate_billing_characters, normalize_speech_text, sha256_hex,
    BillingEstimate, SpeechText, SpeechTextError, BILLING_ESTIMATOR_VERSION, CONTROL_MARKUP_GUARD,
    MAX_SPEECH_TEXT_CHARS, SPEECH_TEXT_POLICY_VERSION,
};

use chrono::{DateTime, SecondsFormat, Utc};
use serde::Serialize;
use std::future::Future;
use std::path::PathBuf;

/// 按当前配置选中的供应商适配器。
///
/// 这是产品层唯一接触 HTTP 客户端的地方：新增供应商只需在这里加一个变体，
/// `generate_clip`、缓存、CLI 与 AppKit 都不需要知道具体是谁在合成。
#[derive(Clone)]
pub struct SpeechAdapter {
    inner: AdapterInner,
}

#[derive(Clone)]
enum AdapterInner {
    /// SenseAudio。
    SenseAudio {
        /// 音色目录客户端。
        catalog: SenseAudioClient,
        /// 合成客户端；与目录分开持有，两者都只为单次请求读取密钥。
        synthesis: SenseAudioClient,
    },
    /// MiniMax。
    MiniMax {
        /// 音色目录客户端。
        catalog: MinimaxClient,
        /// 合成客户端。
        synthesis: MinimaxClient,
    },
    /// Fish Audio。
    FishAudio {
        /// 音色目录客户端。
        catalog: FishAudioClient,
        /// 合成客户端。
        synthesis: FishAudioClient,
    },
}

impl SpeechAdapter {
    /// 按配置里的 provider 与 API Key 环境变量名构造适配器。
    ///
    /// 构造阶段**不读密钥**：缺 key 要等到真正发起请求时才报 `SPEECH_AUTH_FAILED`，
    /// 这样 `speech profile show` 在没配 key 的机器上照样可用。
    pub fn build(config: &SpeechConfig) -> Result<Self, SpeechError> {
        let api_key_env = config.api_key_env.clone();
        let inner = match SpeechProvider::parse(&config.profile.provider) {
            Some(SpeechProvider::SenseAudio) => AdapterInner::SenseAudio {
                catalog: SenseAudioClient::from_environment(&api_key_env).map_err(|error| {
                    SpeechError::VoiceCatalog(VoiceCatalogError::Provider(error))
                })?,
                synthesis: SenseAudioClient::from_environment(&api_key_env).map_err(|error| {
                    SpeechError::VoiceCatalog(VoiceCatalogError::Provider(error))
                })?,
            },
            Some(SpeechProvider::MiniMax) => AdapterInner::MiniMax {
                catalog: MinimaxClient::from_environment(&api_key_env).map_err(|error| {
                    SpeechError::VoiceCatalog(VoiceCatalogError::Provider(error))
                })?,
                synthesis: MinimaxClient::from_environment(&api_key_env).map_err(|error| {
                    SpeechError::VoiceCatalog(VoiceCatalogError::Provider(error))
                })?,
            },
            Some(SpeechProvider::FishAudio) => AdapterInner::FishAudio {
                catalog: FishAudioClient::from_environment(&api_key_env).map_err(|error| {
                    SpeechError::VoiceCatalog(VoiceCatalogError::Provider(error))
                })?,
                synthesis: FishAudioClient::from_environment(&api_key_env).map_err(|error| {
                    SpeechError::VoiceCatalog(VoiceCatalogError::Provider(error))
                })?,
            },
            None => {
                // 配置校验已经拦过未知 provider；到这里说明配置被绕过或被手工改坏。
                return Err(SpeechError::Profile(
                    crate::speech::profile::ProfileError::new(
                        Some("provider"),
                        crate::speech::profile::ProfileErrorReason::UnsupportedProvider,
                        Some(&config.profile.provider),
                    ),
                ));
            }
        };
        Ok(Self { inner })
    }

    /// 当前实际使用的 provider 名。
    pub fn provider(&self) -> &'static str {
        match self.inner {
            AdapterInner::SenseAudio { .. } => SpeechProvider::SenseAudio.as_str(),
            AdapterInner::MiniMax { .. } => SpeechProvider::MiniMax.as_str(),
            AdapterInner::FishAudio { .. } => SpeechProvider::FishAudio.as_str(),
        }
    }

    /// 拉取账号当前可见的音色目录。
    pub async fn fetch_catalog(&self) -> Result<Vec<CatalogVoice>, ProviderError> {
        match &self.inner {
            AdapterInner::SenseAudio { catalog, .. } => catalog.fetch_catalog().await,
            AdapterInner::MiniMax { catalog, .. } => catalog.fetch_catalog().await,
            AdapterInner::FishAudio { catalog, .. } => catalog.fetch_catalog().await,
        }
    }

    /// 发起一次同步合成；provider-neutral 请求在各家 adapter 内映射成自己的请求形状。
    pub async fn synthesize(
        &self,
        request: &generate::SpeechSynthesisRequest,
    ) -> Result<SynthesisResponse, ProviderError> {
        match &self.inner {
            AdapterInner::SenseAudio { synthesis, .. } => {
                synthesis
                    .synthesize(&senseaudio::SynthesisRequest::from(request))
                    .await
            }
            AdapterInner::MiniMax { synthesis, .. } => {
                synthesis
                    .synthesize(&MinimaxSynthesisRequest::from(request))
                    .await
            }
            AdapterInner::FishAudio { synthesis, .. } => {
                synthesis
                    .synthesize(&FishAudioSynthesisRequest::from(request))
                    .await
            }
        }
    }

    /// 按 ID 查询单个音色。只有能单个查询的渠道会真的发请求。
    pub async fn fetch_voice(
        &self,
        voice_id: &str,
    ) -> Result<provider::VoiceLookup, ProviderError> {
        match &self.inner {
            AdapterInner::FishAudio { catalog, .. } => catalog.fetch_voice(voice_id).await,
            _ => Ok(provider::VoiceLookup::Unsupported),
        }
    }
}

/// `speech profile` 的操作名。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileOperation {
    /// `speech profile show`
    Show,
    /// `speech profile set`
    Set,
    /// `speech profile reset`
    Reset,
}

impl ProfileOperation {
    /// 收据中 `operation` 字段的稳定取值。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Show => "profile_show",
            Self::Set => "profile_set",
            Self::Reset => "profile_reset",
        }
    }
}

/// 结构化 warning：`code` 稳定，`reason` 说明为什么不能宣称当前可用。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SpeechWarning {
    /// 稳定 warning code。
    pub code: &'static str,
    /// 稳定原因字符串。
    pub reason: &'static str,
    /// 面向人类的说明。
    pub message: String,
}

impl SpeechWarning {
    /// 未验证 Voice Profile 的 warning code。
    pub const UNVERIFIED_CODE: &'static str = "SPEECH_VOICE_UNVERIFIED";
    /// 常规导出省略某条音频链接的 warning code（音频是可选的，主体导出仍成功）。
    pub const EXPORT_AUDIO_OMITTED_CODE: &'static str = "SPEECH_AUDIO_LINK_OMITTED";
    /// 常规导出读不到可信 Speech Export Manifest 的 warning code。
    pub const EXPORT_MANIFEST_UNUSABLE_CODE: &'static str = "SPEECH_EXPORT_MANIFEST_UNUSABLE";
    /// 非权威 export locator 投影没能更新的 warning code。
    pub const EXPORT_LOCATOR_STALE_CODE: &'static str = "SPEECH_EXPORT_LOCATOR_STALE";
    /// 刷新失败、正在展示旧缓存目录时的 warning code。
    pub const STALE_CATALOG_CODE: &'static str = "SPEECH_VOICE_CATALOG_STALE";
    /// 账号目录三组全缺、当前没有任何可用音色时的 warning code。
    pub const EMPTY_CATALOG_CODE: &'static str = "SPEECH_VOICE_CATALOG_EMPTY";

    /// 构造未验证 warning；`reason` 为 `None` 表示磁盘上的 Voice Profile 本来就没被验证过。
    pub fn unverified(reason: Option<UnverifiedReason>) -> Self {
        let clause = match reason {
            None => "This stored Voice Profile is not verified against a current Voice Catalog.",
            Some(UnverifiedReason::NoCatalog) => {
                "No Voice Catalog was available, so voice availability was not checked."
            }
            Some(UnverifiedReason::StaleCatalog) => {
                "The cached Voice Catalog is older than 24 hours and is not current permission evidence."
            }
            Some(UnverifiedReason::OtherProvider) => {
                "The available Voice Catalog belongs to a different Speech Provider, so voice availability was not checked."
            }
        };
        // 只有 set/reset 会写入文件；show 只是读取磁盘上的状态。
        let consequence = if reason.is_some() {
            "The Voice Profile is saved as unverified and cannot authorize a Speech Attempt until generation-time validation succeeds."
        } else {
            "It cannot authorize a Speech Attempt until generation-time validation succeeds."
        };
        Self {
            code: Self::UNVERIFIED_CODE,
            reason: reason
                .map(UnverifiedReason::as_str)
                .unwrap_or(machine::STORED_UNVERIFIED_REASON),
            message: format!("{clause} {consequence}"),
        }
    }

    /// 构造 stale Voice Catalog 回退时的诚实 warning。
    pub fn stale_catalog(fetched_at: DateTime<Utc>, refresh_reason: &str) -> Self {
        let fetched_at = fetched_at.to_rfc3339();
        Self {
            code: Self::STALE_CATALOG_CODE,
            reason: "stale_catalog",
            message: format!(
                "Voice Catalog refresh failed ({refresh_reason}); showing the catalog fetched at {fetched_at}. It is stale and is not current permission evidence."
            ),
        }
    }

    /// 账号可见目录为空：合法，但不能当成任何音色的权限证据。
    pub fn empty_catalog() -> Self {
        Self {
            code: Self::EMPTY_CATALOG_CODE,
            reason: "empty_catalog",
            message: "账号未返回音色。This catalog contains no voices and cannot authorize a Speech Attempt.".to_string(),
        }
    }
}

/// profile use case 的错误。
#[derive(Debug)]
pub enum SpeechError {
    /// Speech 状态根不可用或磁盘配置不可信。
    Storage(SpeechStoreError),
    /// Profile 本地校验失败。
    Profile(ProfileError),
    /// Voice Catalog 缓存或供应商访问失败。
    VoiceCatalog(provider::VoiceCatalogError),
    /// 新鲜 Voice Catalog 明确没有这个音色。
    VoiceUnavailable {
        /// Speech Provider。
        provider: String,
        /// 被拒绝的音色 ID。
        voice_id: String,
    },
    /// 该渠道不支持按 ID 查询单个音色，因而不能接受手填的自定义音色。
    VoiceImportUnsupported {
        /// Speech Provider。
        provider: String,
    },
}

impl std::fmt::Display for SpeechError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Storage(error) => write!(f, "{error}"),
            Self::Profile(error) => write!(f, "{}", error.message()),
            Self::VoiceCatalog(error) => write!(f, "{error}"),
            Self::VoiceUnavailable { provider, voice_id } => write!(
                f,
                "voice '{voice_id}' is not available for provider '{provider}'"
            ),
            Self::VoiceImportUnsupported { provider } => write!(
                f,
                "provider '{provider}' cannot look up a single voice by id"
            ),
        }
    }
}

/// 一次 profile 操作的结果。
#[derive(Debug)]
pub struct ProfileOutcome {
    /// 操作名。
    pub operation: ProfileOperation,
    /// 落盘后的非秘密配置。
    pub config: SpeechConfig,
    /// 配置文件路径。
    pub config_path: PathBuf,
    /// 结构化 warning。
    pub warnings: Vec<SpeechWarning>,
}

impl ProfileOutcome {
    /// 转换成 Machine JSON 响应。
    pub fn to_machine_response(&self) -> SpeechProfileResponse {
        SpeechProfileResponse::new(
            self.operation,
            &self.config,
            &self.config_path,
            self.warnings.clone(),
        )
    }
}

fn finish(
    operation: ProfileOperation,
    config: SpeechConfig,
    store: &SpeechStore,
    warnings: Vec<SpeechWarning>,
) -> ProfileOutcome {
    ProfileOutcome {
        operation,
        config,
        config_path: store.config_path(),
        warnings,
    }
}

/// 读取全局 Voice Profile。不联网，也不创建任何文件。
pub fn show_profile(store: &SpeechStore) -> Result<ProfileOutcome, SpeechError> {
    let config = store.load_config().map_err(SpeechError::Storage)?;
    let warnings = if config.profile.verification.status == VerificationStatus::Verified {
        Vec::new()
    } else {
        vec![SpeechWarning::unverified(None)]
    };
    Ok(finish(ProfileOperation::Show, config, store, warnings))
}

/// 当前渠道与钱包组合下的默认密钥变量名。
///
/// 必须**同时**看渠道和钱包：只看渠道会拿 MiniMax 的按量默认值去和订阅变量名比较，
/// 永远不相等，于是「切回按量计费」时变量名就再也切不回去了。
fn default_key_env_for(config: &SpeechConfig) -> String {
    default_key_env(
        SpeechProvider::parse(&config.profile.provider),
        config.credential,
    )
}

/// 目标渠道与钱包组合对应的默认密钥变量名。
fn default_key_env(provider: Option<SpeechProvider>, credential: CredentialKind) -> String {
    match provider {
        Some(provider) => provider.default_api_key_env_for(credential).to_string(),
        None => credential.default_api_key_env().to_string(),
    }
}

/// 设置全局 Voice Profile。
///
/// 顺序固定：本地结构/范围校验 → API Key 环境变量名校验 → 目录可用性决策 → 落盘。
/// 只有通过校验才会写入；新鲜目录缺少该音色时返回 `SPEECH_VOICE_UNAVAILABLE` 且不落盘。
pub fn set_profile(
    store: &SpeechStore,
    draft: &ProfileDraft,
    catalog_source: &dyn VoiceCatalogSource,
    now: DateTime<Utc>,
) -> Result<ProfileOutcome, SpeechError> {
    let current = store.load_config().map_err(SpeechError::Storage)?;
    let profile =
        profile::resolve_profile(&current.profile, draft).map_err(SpeechError::Profile)?;

    // 凭证先于 API Key 环境变量名决定：换了渠道或换了钱包，就必须换读哪个环境变量，
    // 否则会拿着 SenseAudio 的环境变量名去调 MiniMax，得到一个毫无线索的 401。
    let credential = match draft.credential.as_deref() {
        Some(raw) => {
            profile::resolve_credential(&profile.provider, raw).map_err(SpeechError::Profile)?
        }
        None => {
            let provider = SpeechProvider::parse(&profile.provider);
            if provider.is_some_and(|provider| provider.supports_credential_selection()) {
                current.credential
            } else {
                // SenseAudio 只有一个 Bearer 凭证；把历史配置里的选择抹平，避免展示一个
                // 对当前渠道毫无意义的字段。
                provider
                    .map(|provider| provider.default_credential())
                    .unwrap_or_default()
            }
        }
    };
    let provider_changed = profile.provider != current.profile.provider;
    let api_key_env = match draft.api_key_env {
        Some(ref raw) => profile::parse_api_key_env(raw).map_err(SpeechError::Profile)?,
        // 只有在当前变量名还是「旧渠道/旧钱包的默认值」时才跟着换。用户显式指定的
        // 变量名是他的选择，自动覆盖会让一次普通的计费方式切换静默改变密钥来源；
        // 反过来，换渠道时带着上一家的默认变量名去调新供应商只会得到一个指向错误
        // 变量的 401，所以那一种情况必须跟着换。
        None if provider_changed
            || (credential != current.credential
                && current.api_key_env == default_key_env_for(&current)) =>
        {
            default_key_env(SpeechProvider::parse(&profile.provider), credential)
        }
        None => current.api_key_env.clone(),
    };

    let availability = catalog_source.current_catalog(&profile.provider);
    let (profile, warnings) = match catalog::verify_voice(&profile, &availability, now) {
        VoiceVerification::Verified => {
            let mut verified = profile;
            verified.verification = ProfileVerification::verified(&format_timestamp(now));
            (verified, Vec::new())
        }
        VoiceVerification::Unverified(reason) => {
            (profile, vec![SpeechWarning::unverified(Some(reason))])
        }
        VoiceVerification::Unavailable => {
            return Err(SpeechError::VoiceUnavailable {
                provider: profile.provider,
                voice_id: profile.voice_id,
            })
        }
    };

    let config = SpeechConfig {
        api_key_env,
        credential,
        profile,
        // 预算是独立维护项：profile set 不得悄悄把它重置回默认值。
        cache_budget_bytes: current.cache_budget_bytes,
    };
    store.save_config(&config).map_err(SpeechError::Storage)?;
    Ok(finish(ProfileOperation::Set, config, store, warnings))
}

/// 恢复默认全局 Voice Profile。
///
/// 只重置 Profile 本身；`api_key_env`、`credential` 等非秘密配置项保持不变。不联网。
pub fn reset_profile(store: &SpeechStore) -> Result<ProfileOutcome, SpeechError> {
    let mut config = store.load_config().map_err(SpeechError::Storage)?;
    config.profile = VoiceProfile::default();
    store.save_config(&config).map_err(SpeechError::Storage)?;
    let warnings = vec![SpeechWarning::unverified(Some(UnverifiedReason::NoCatalog))];
    Ok(finish(ProfileOperation::Reset, config, store, warnings))
}

/// `speech voice`：一次自定义音色操作的结果。
#[derive(Debug)]
pub struct CustomVoiceOutcome {
    /// 操作针对的渠道（规范名）。
    pub provider: String,
    /// 操作完成后本机保存的完整列表。
    pub voices: Vec<CatalogVoice>,
    /// 刚被加入或移除的条目 ID；`list` 时为 `None`。
    pub voice_id: Option<String>,
}

/// 把一个用户指定的音色加入本机自定义音色列表。
///
/// 顺序固定：先向供应商核实这个 ID（能核实就说明渠道支持），再落盘。核实不通过的
/// ID 不会进去：一个拼错的 ID 一旦进了本地目录，错误会拖到第一次语音生成时才暴露，
/// 而那时请求已经发出、钱已经花了。
///
/// 核实由调用方注入（与目录刷新同一个 seam）：store 不发网络请求。
pub async fn add_custom_voice<F, Fut>(
    store: &SpeechStore,
    provider: &str,
    voice_id: &str,
    name: Option<&str>,
    fetch: F,
) -> Result<CustomVoiceOutcome, SpeechError>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<provider::VoiceLookup, ProviderError>>,
{
    let target = SpeechProvider::parse(provider).ok_or_else(|| {
        SpeechError::Profile(profile::ProfileError::new(
            Some("provider"),
            profile::ProfileErrorReason::UnsupportedProvider,
            Some(provider),
        ))
    })?;
    if !target.supports_voice_lookup() {
        return Err(SpeechError::VoiceImportUnsupported {
            provider: target.as_str().to_string(),
        });
    }

    let voice_id = voice_id.trim();
    if voice_id.is_empty() {
        return Err(SpeechError::Profile(profile::ProfileError::new(
            Some("voice_id"),
            profile::ProfileErrorReason::Missing,
            None,
        )));
    }
    let name = name.map(str::trim).filter(|name| !name.is_empty());
    if let Some(name) = name {
        if name.chars().any(char::is_control) {
            return Err(SpeechError::Profile(profile::ProfileError::new(
                Some("name"),
                profile::ProfileErrorReason::InvalidFormat,
                Some(name),
            )));
        }
    }

    let mut entry = match fetch().await {
        Ok(provider::VoiceLookup::Found(voice)) => voice,
        Ok(provider::VoiceLookup::Unsupported) => {
            return Err(SpeechError::VoiceImportUnsupported {
                provider: target.as_str().to_string(),
            })
        }
        Ok(provider::VoiceLookup::Missing) => {
            return Err(SpeechError::VoiceUnavailable {
                provider: target.as_str().to_string(),
                voice_id: voice_id.to_string(),
            })
        }
        Err(error) => {
            return Err(SpeechError::VoiceCatalog(
                provider::VoiceCatalogError::Provider(error),
            ))
        }
    };

    // 用户给的名字优先：他可能就是想让下拉框里显示一个自己认得出的标签。
    if let Some(name) = name {
        entry.voice_name = name.to_string();
    }
    entry.voice_id = voice_id.to_string();
    entry.source_type = catalog::CatalogSourceType::Custom;

    let mut voices = store
        .load_custom_voices(target.as_str())
        .map_err(SpeechError::Storage)?;
    voices.retain(|voice| voice.voice_id != entry.voice_id);
    voices.push(entry);
    store
        .save_custom_voices(target.as_str(), &voices)
        .map_err(SpeechError::Storage)?;

    Ok(CustomVoiceOutcome {
        provider: target.as_str().to_string(),
        voices,
        voice_id: Some(voice_id.to_string()),
    })
}

/// 从本机自定义音色列表里移除一个条目。不联网，幂等。
pub fn remove_custom_voice(
    store: &SpeechStore,
    provider: &str,
    voice_id: &str,
) -> Result<CustomVoiceOutcome, SpeechError> {
    let target = SpeechProvider::parse(provider).ok_or_else(|| {
        SpeechError::Profile(profile::ProfileError::new(
            Some("provider"),
            profile::ProfileErrorReason::UnsupportedProvider,
            Some(provider),
        ))
    })?;
    let voice_id = voice_id.trim();
    let mut voices = store
        .load_custom_voices(target.as_str())
        .map_err(SpeechError::Storage)?;
    voices.retain(|voice| voice.voice_id != voice_id);
    store
        .save_custom_voices(target.as_str(), &voices)
        .map_err(SpeechError::Storage)?;
    Ok(CustomVoiceOutcome {
        provider: target.as_str().to_string(),
        voices,
        voice_id: Some(voice_id.to_string()),
    })
}

/// 列出本机自定义音色。不联网，也不创建任何文件。
pub fn list_custom_voices(
    store: &SpeechStore,
    provider: &str,
) -> Result<CustomVoiceOutcome, SpeechError> {
    let target = SpeechProvider::parse(provider).ok_or_else(|| {
        SpeechError::Profile(profile::ProfileError::new(
            Some("provider"),
            profile::ProfileErrorReason::UnsupportedProvider,
            Some(provider),
        ))
    })?;
    let voices = store
        .load_custom_voices(target.as_str())
        .map_err(SpeechError::Storage)?;
    Ok(CustomVoiceOutcome {
        provider: target.as_str().to_string(),
        voices,
        voice_id: None,
    })
}

/// `speech cache clear`：删除可淘汰 Cached Speech Clip，并显式清除没有有效音频的
/// clip 级阻塞态（unknown gate / provider-succeeded-no-artifact）。
///
/// 正在生成、播放、导出或持锁的 entry 跳过；这是用户显式维护动作，也是
/// ADR 0007 允许的「用户明确清除该状态」入口，因此不清除锁定的 entry，
/// 不终止正在进行的操作。
pub fn clear_speech_cache(
    store: &SpeechStore,
    now: DateTime<Utc>,
) -> Result<CacheClearReport, SpeechError> {
    ClipCache::new(store.clone())
        .clear_cache(now)
        .map_err(|error| SpeechError::Storage(storage_error(error)))
}

/// `speech cache status`：只读的本地预算/占用视图（实施 spec 5.7）。
///
/// 不联网、不删除、不改写 clip 状态：budget、used bytes、已接受/锁定/损坏 entry 数与
/// 可回收的孤立 version 目录数都在这里报告。
pub fn speech_cache_status(store: &SpeechStore) -> Result<CacheStatusReport, SpeechError> {
    ClipCache::new(store.clone())
        .cache_status()
        .map_err(|error| SpeechError::Storage(storage_error(error)))
}

/// `speech history clear`：只删除 attempt history，不清缓存、不清 unknown gate、
/// 不碰用户导出（实施 spec 5.7）。阻塞态仍只能由 `--regenerate` 或
/// `speech cache clear` 解除。
pub fn clear_speech_history(
    store: &SpeechStore,
    now: DateTime<Utc>,
) -> Result<HistoryClearReport, SpeechError> {
    ClipCache::new(store.clone())
        .clear_history(now)
        .map_err(|error| SpeechError::Storage(storage_error(error)))
}

/// 把 clip 缓存错误收敩成稳定的 Speech 存储错误；不引入新的错误码。
fn storage_error(error: ClipCacheError) -> SpeechStoreError {
    match error {
        ClipCacheError::Unavailable { path, message } => {
            SpeechStoreError::Unavailable { path, message }
        }
        ClipCacheError::Corrupt { path, reason } => SpeechStoreError::Unavailable {
            path,
            message: format!("the Speech cache entry is {reason}"),
        },
        ClipCacheError::UnsupportedSchemaVersion { path, version } => {
            SpeechStoreError::Unavailable {
                path,
                message: format!("unsupported Speech cache schema version {version}"),
            }
        }
    }
}

fn format_timestamp(now: DateTime<Utc>) -> String {
    now.to_rfc3339_opts(SecondsFormat::Secs, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use tempfile::TempDir;

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-09-11T12:00:00Z")
            .expect("timestamp")
            .with_timezone(&Utc)
    }

    fn store() -> (TempDir, SpeechStore) {
        let home = tempfile::tempdir().expect("temp home");
        let store = SpeechStore::from_home(home.path());
        (home, store)
    }

    fn catalog_at(fetched_at: DateTime<Utc>, voice_ids: &[&str]) -> CatalogAvailability {
        CatalogAvailability::Available(VoiceCatalog {
            provider: SENSEAUDIO_PROVIDER.to_string(),
            fetched_at,
            voices: voice_ids
                .iter()
                .map(|voice_id| CatalogVoice {
                    source_type: catalog::CatalogSourceType::System,
                    voice_id: voice_id.to_string(),
                    voice_name: format!("voice {voice_id}"),
                    emotion_label: Some("平稳".to_string()),
                    style_label: None,
                    description: vec!["平稳".to_string()],
                    created_time: None,
                })
                .collect(),
        })
    }

    struct FixedSource(CatalogAvailability);

    impl VoiceCatalogSource for FixedSource {
        fn current_catalog(&self, _provider: &str) -> CatalogAvailability {
            self.0.clone()
        }
    }

    /// 负向控制：本地校验失败时不允许触碰目录来源。
    struct PanicSource;

    impl VoiceCatalogSource for PanicSource {
        fn current_catalog(&self, _provider: &str) -> CatalogAvailability {
            panic!("profile validation must fail before any catalog lookup")
        }
    }

    fn draft(voice_id: &str) -> ProfileDraft {
        ProfileDraft {
            voice_id: Some(voice_id.to_string()),
            ..ProfileDraft::default()
        }
    }

    #[test]
    fn set_with_a_fresh_catalog_hit_verifies_the_profile() {
        let (_home, store) = store();
        let source = FixedSource(catalog_at(now() - Duration::hours(1), &[DEFAULT_VOICE_ID]));

        let outcome = set_profile(&store, &draft(DEFAULT_VOICE_ID), &source, now()).expect("set");

        assert_eq!(outcome.operation, ProfileOperation::Set);
        assert_eq!(
            outcome.config.profile.verification.status,
            VerificationStatus::Verified
        );
        assert_eq!(
            outcome.config.profile.verification.verified_at.as_deref(),
            Some("2026-09-11T12:00:00Z")
        );
        assert!(outcome.warnings.is_empty());

        let stored = store.load_config().expect("stored config");
        assert_eq!(
            stored.profile.verification.status,
            VerificationStatus::Verified
        );
        assert_eq!(
            stored.profile.verification.verified_at.as_deref(),
            Some("2026-09-11T12:00:00Z")
        );
    }

    #[test]
    fn set_with_a_fresh_catalog_miss_fails_without_writing_anything() {
        let (_home, store) = store();
        let source = FixedSource(catalog_at(now(), &["female_0007_b"]));

        let error = set_profile(&store, &draft(DEFAULT_VOICE_ID), &source, now())
            .expect_err("missing voice");

        match error {
            SpeechError::VoiceUnavailable { provider, voice_id } => {
                assert_eq!(provider, SENSEAUDIO_PROVIDER);
                assert_eq!(voice_id, DEFAULT_VOICE_ID);
            }
            other => panic!("unexpected error: {other:?}"),
        }
        assert!(
            !store.config_path().exists(),
            "an unavailable voice must not be persisted"
        );
    }

    #[test]
    fn set_with_a_stale_catalog_saves_unverified_with_a_stable_reason() {
        let (_home, store) = store();
        let source = FixedSource(catalog_at(now() - Duration::hours(25), &[DEFAULT_VOICE_ID]));

        let outcome = set_profile(&store, &draft(DEFAULT_VOICE_ID), &source, now()).expect("set");

        assert_eq!(
            outcome.config.profile.verification.status,
            VerificationStatus::Unverified
        );
        assert_eq!(outcome.config.profile.verification.verified_at, None);
        assert_eq!(outcome.warnings.len(), 1);
        assert_eq!(outcome.warnings[0].code, SpeechWarning::UNVERIFIED_CODE);
        assert_eq!(outcome.warnings[0].reason, "stale_catalog");
        assert_eq!(
            store
                .load_config()
                .expect("stored")
                .profile
                .verification
                .status,
            VerificationStatus::Unverified
        );
    }

    #[test]
    fn set_without_a_catalog_saves_unverified_with_a_stable_reason() {
        let (_home, store) = store();
        let source = NoCatalogSource;

        let outcome = set_profile(&store, &draft(DEFAULT_VOICE_ID), &source, now()).expect("set");

        assert_eq!(outcome.warnings.len(), 1);
        assert_eq!(outcome.warnings[0].reason, "no_catalog");
        assert_eq!(outcome.config.api_key_env, DEFAULT_API_KEY_ENV);
    }

    #[test]
    fn set_validates_locally_before_consulting_the_catalog() {
        let (_home, store) = store();
        let invalid = ProfileDraft {
            voice_id: Some(DEFAULT_VOICE_ID.to_string()),
            speed: Some("1.005".to_string()),
            ..ProfileDraft::default()
        };

        let error = set_profile(&store, &invalid, &PanicSource, now()).expect_err("invalid speed");

        match error {
            SpeechError::Profile(error) => {
                assert_eq!(error.field, Some("speed"));
                assert_eq!(error.reason, ProfileErrorReason::NotHundredth);
            }
            other => panic!("unexpected error: {other:?}"),
        }
        assert!(!store.config_path().exists());
    }

    #[test]
    fn set_never_carries_forward_a_stored_verified_status() {
        let (_home, store) = store();
        let verified_source = FixedSource(catalog_at(now(), &[DEFAULT_VOICE_ID]));
        set_profile(&store, &draft(DEFAULT_VOICE_ID), &verified_source, now()).expect("verify");
        assert_eq!(
            store
                .load_config()
                .expect("stored")
                .profile
                .verification
                .status,
            VerificationStatus::Verified
        );

        let outcome = set_profile(
            &store,
            &ProfileDraft {
                voice_id: Some(DEFAULT_VOICE_ID.to_string()),
                speed: Some("1.5".to_string()),
                ..ProfileDraft::default()
            },
            &NoCatalogSource,
            now() + Duration::hours(1),
        )
        .expect("set again");

        assert_eq!(
            outcome.config.profile.verification.status,
            VerificationStatus::Unverified
        );
        assert_eq!(outcome.warnings[0].reason, "no_catalog");
        let stored = store.load_config().expect("stored");
        assert_eq!(
            stored.profile.verification.status,
            VerificationStatus::Unverified
        );
        assert_eq!(stored.profile.verification.verified_at, None);
    }

    #[test]
    fn set_persists_the_api_key_environment_variable_name_only() {
        let (_home, store) = store();
        let draft = ProfileDraft {
            voice_id: Some(DEFAULT_VOICE_ID.to_string()),
            api_key_env: Some("CUSTOM_SENSEAUDIO_KEY".to_string()),
            ..ProfileDraft::default()
        };

        let outcome = set_profile(&store, &draft, &NoCatalogSource, now()).expect("set");

        assert_eq!(outcome.config.api_key_env, "CUSTOM_SENSEAUDIO_KEY");
        let raw = std::fs::read_to_string(store.config_path()).expect("read config");
        assert!(raw.contains("CUSTOM_SENSEAUDIO_KEY"));
    }

    #[test]
    fn set_rejects_an_invalid_api_key_environment_name() {
        let (_home, store) = store();
        let draft = ProfileDraft {
            voice_id: Some(DEFAULT_VOICE_ID.to_string()),
            api_key_env: Some("NOT A NAME".to_string()),
            ..ProfileDraft::default()
        };

        let error = set_profile(&store, &draft, &NoCatalogSource, now()).expect_err("bad env name");

        match error {
            SpeechError::Profile(error) => {
                assert_eq!(error.field, Some("api_key_env"));
            }
            other => panic!("unexpected error: {other:?}"),
        }
        assert!(!store.config_path().exists());
    }

    #[test]
    fn reset_restores_defaults_and_keeps_the_api_key_env_name() {
        let (_home, store) = store();
        let verified_source = FixedSource(catalog_at(now(), &["female_0007_b"]));
        set_profile(
            &store,
            &ProfileDraft {
                voice_id: Some("female_0007_b".to_string()),
                speed: Some("1.75".to_string()),
                api_key_env: Some("CUSTOM_SENSEAUDIO_KEY".to_string()),
                ..ProfileDraft::default()
            },
            &verified_source,
            now(),
        )
        .expect("set");

        let outcome = reset_profile(&store).expect("reset");

        assert_eq!(outcome.operation, ProfileOperation::Reset);
        assert_eq!(outcome.config.profile, VoiceProfile::default());
        assert_eq!(outcome.config.api_key_env, "CUSTOM_SENSEAUDIO_KEY");
        assert_eq!(outcome.warnings[0].reason, "no_catalog");

        let stored = store.load_config().expect("stored");
        assert_eq!(stored.profile, VoiceProfile::default());
        assert_eq!(
            stored.profile.verification.status,
            VerificationStatus::Unverified
        );
    }

    #[test]
    fn show_reports_stored_state_honestly() {
        let (_home, store) = store();

        let default = show_profile(&store).expect("show default");
        assert_eq!(default.operation, ProfileOperation::Show);
        assert_eq!(default.config.profile, VoiceProfile::default());
        assert_eq!(default.warnings.len(), 1);
        assert_eq!(default.warnings[0].reason, "stored_unverified");

        let verified_source = FixedSource(catalog_at(now(), &[DEFAULT_VOICE_ID]));
        set_profile(&store, &draft(DEFAULT_VOICE_ID), &verified_source, now()).expect("verify");

        let verified = show_profile(&store).expect("show verified");
        assert_eq!(
            verified.config.profile.verification.status,
            VerificationStatus::Verified
        );
        assert!(verified.warnings.is_empty());
    }

    #[test]
    fn show_does_not_create_the_speech_root() {
        let (_home, store) = store();

        show_profile(&store).expect("show");

        assert!(!store.root().exists());
    }
}
