//! 中立的 Speech Provider 层：供应商注册表、凭证种类与共用结果类型。
//!
//! 这里不拥有任何供应商特有的 HTTP 形状。产品层（`generate_clip`、Voice Catalog
//! 验证、缓存）只依赖本模块的类型；SenseAudio 与 MiniMax 各自在 adapter 里把自己的
//! 请求/响应翻译成这里的形状。新增供应商不需要改动产品层。
//!
//! `ProviderError` 刻意保持粗粒度：诊断信息不得回显 Authorization 头或不受信的响应体。

use crate::speech::catalog::{CatalogVoice, VoiceCatalog, VoiceCatalogSource};
use crate::speech::store::{SpeechStore, SpeechStoreError};
use crate::speech::SpeechWarning;
use chrono::{DateTime, Utc};
use std::fmt;
use std::future::Future;

/// 支持的 Speech Provider。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpeechProvider {
    /// SenseAudio（含首版实现）。
    SenseAudio,
    /// MiniMax 开放平台语音合成。
    MiniMax,
    /// Fish Audio 语音合成。
    FishAudio,
}

/// 已支持 provider 的稳定字符串，按此顺序遍历。
pub const SUPPORTED_PROVIDERS: &[SpeechProvider] = &[
    SpeechProvider::SenseAudio,
    SpeechProvider::MiniMax,
    SpeechProvider::FishAudio,
];

impl SpeechProvider {
    /// 稳定的机器可读标识，也是 `config.json` 与 Machine JSON 里的取值。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SenseAudio => "senseaudio",
            Self::MiniMax => "minimax",
            Self::FishAudio => "fishaudio",
        }
    }

    /// 解析用户输入的 provider 名；不区分大小写并容忍首尾空白。
    ///
    /// 解析失败时返回 `None`，由调用方转成结构化的 profile 校验错误；这里不自己造错误类型，
    /// 避免 provider 层反向依赖 profile 层。
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "senseaudio" => Some(Self::SenseAudio),
            "minimax" => Some(Self::MiniMax),
            // 官方站点与文档叫 "Fish Audio"，命令行上一个词更方便；三个名字都收，
            // 但 `as_str` 永远输出规范形式，因此配置里不会出现别名。
            "fishaudio" | "fish-audio" | "fish" => Some(Self::FishAudio),
            _ => None,
        }
    }

    /// 该 provider 的默认 API Key 环境变量名。
    pub const fn default_api_key_env(self) -> &'static str {
        match self {
            Self::SenseAudio => "SENSEAUDIO_API_KEY",
            Self::MiniMax => crate::speech::profile::DEFAULT_API_KEY_ENV_MINIMAX,
            Self::FishAudio => crate::speech::profile::DEFAULT_API_KEY_ENV_FISH,
        }
    }

    /// 该 provider 的默认凭证种类。
    pub const fn default_credential(self) -> CredentialKind {
        match self {
            Self::SenseAudio => CredentialKind::ApiPoints,
            Self::MiniMax => CredentialKind::ApiPoints,
            Self::FishAudio => CredentialKind::ApiPoints,
        }
    }

    /// 该 provider 的默认合成模型。
    pub const fn default_model(self) -> &'static str {
        match self {
            Self::SenseAudio => "sensenova-tts-2.0",
            Self::MiniMax => "speech-2.8-hd",
            // Fish Audio 的 `s3-pro-free` 与 `s3-pro` 是同一个模型，差别只在计费与
            // 公平使用限制。默认取免费档：没有充值也能真的跑通一次。
            Self::FishAudio => crate::speech::profile::DEFAULT_MODEL_FISH,
        }
    }

    /// 该 provider 的默认音色 ID。
    ///
    /// 默认音色必须在使用前通过当前 Voice Catalog 验证；不可用时要求用户选择，
    /// 不能自动换成目录里的第一个音色。
    pub const fn default_voice_id(self) -> &'static str {
        match self {
            Self::SenseAudio => "male_0004_a",
            Self::MiniMax => "male-qn-qingse",
            Self::FishAudio => crate::speech::profile::DEFAULT_VOICE_ID_FISH,
        }
    }

    /// 该 provider 是否支持在订阅 Key 与按量计费 API Key 之间切换。
    pub const fn supports_credential_selection(self) -> bool {
        matches!(self, Self::MiniMax)
    }

    /// 该渠道在该钱包下默认读取的密钥变量名。
    ///
    /// 两个维度不能搞混：支持凭证选择的渠道由钱包决定变量名，其余渠道只有一个钱包，
    /// 变量名只能来自渠道本身。统一用 `credential.default_api_key_env()` 会得出
    /// `MINIMAX_API_KEY`——切到 SenseAudio 或 Fish Audio 后就会拿着 MiniMax 的变量名
    /// 去调别家，得到一个指向错误变量名的 401。
    pub const fn default_api_key_env_for(self, credential: CredentialKind) -> &'static str {
        if self.supports_credential_selection() {
            credential.default_api_key_env()
        } else {
            self.default_api_key_env()
        }
    }

    /// 该 provider 是否接受声调（pitch）参数。
    ///
    /// Fish Audio 的 TTS 合同没有 pitch 字段：发过去只会被忽略。profile 因此不能
    /// 声称一个供应商做不到的参数，否则同一个 profile 在两个渠道上会给出不同的声音。
    pub const fn supports_pitch(self) -> bool {
        !matches!(self, Self::FishAudio)
    }

    /// 该 provider 是否支持按 ID 查询单个音色。
    ///
    /// 这是「自定义音色」能力的前提：用户手填一个 ID 时，渠道必须能回答「这个 ID
    /// 真的存在吗」。答不出来的渠道不能接受手填条目，否则一个拼错的 ID 会一路
    /// 通过本地目录校验，直到生成时才被供应商拒绝。
    pub const fn supports_voice_lookup(self) -> bool {
        matches!(self, Self::FishAudio)
    }
}

impl fmt::Display for SpeechProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 一家供应商内部的凭证种类。
///
/// 两者在 HTTP 层是同一个 `Authorization: Bearer`，差异只在计费侧：按量计费扣账户余额，
/// 订阅 Key 扣订阅额度。因此凭证种类**不进入** Voice Profile，也不参与 `clip_id` ——
/// 同一段文本用哪种钱包付费，产出的音频身份完全一样。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CredentialKind {
    /// 按量计费 API Key（API 积分），默认。
    #[default]
    ApiPoints,
    /// 订阅 Key（M Plan 订阅套餐与已购积分）。
    Subscription,
}

impl CredentialKind {
    /// 稳定的机器可读字符串，也是 `config.json` 的取值。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ApiPoints => "api_points",
            Self::Subscription => "subscription",
        }
    }

    /// 解析用户输入的凭证种类；接受 `api_points` 与 `subscription`。
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "api_points" | "api-points" | "api" => Some(Self::ApiPoints),
            "subscription" | "subscribe" => Some(Self::Subscription),
            _ => None,
        }
    }

    /// 该凭证种类默认使用的环境变量名。
    pub const fn default_api_key_env(self) -> &'static str {
        match self {
            Self::ApiPoints => crate::speech::profile::DEFAULT_API_KEY_ENV_MINIMAX,
            Self::Subscription => crate::speech::profile::DEFAULT_API_KEY_ENV_MINIMAX_SUBSCRIPTION,
        }
    }

    /// 面向人类的一句话说明；不含任何密钥。
    pub const fn description(self) -> &'static str {
        match self {
            Self::ApiPoints => "按量计费 API Key（API 积分）",
            Self::Subscription => "订阅 Key（M Plan 订阅套餐与已购积分）",
        }
    }
}

impl fmt::Display for CredentialKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 供应商失败。
///
/// 变体刻意保持粗粒度且跨供应商一致：它们描述的是「本地能确定的事实」，不是供应商的原始
/// 错误码。供应商的原始状态码不进入这个类型，避免机器消费者依赖某一家供应商的 JSON 结构。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderError {
    /// 配置的 API Key 环境变量缺失或为空。
    MissingApiKey,
    /// 供应商拒绝了当前凭证。
    AuthenticationFailed,
    /// 供应商要求调用方降速。
    RateLimited,
    /// 账户额度耗尽：按量余额不足，或订阅套餐资源用尽。
    ///
    /// 这是可由用户直接采取行动（充值 / 换凭证 / 等额度刷新）的条件，因此不能混进
    /// `ProviderFailed`，否则 CLI 只会给一句笼统的「供应商拒绝」。
    QuotaExhausted,
    /// 请求未能拿到响应。
    Transport,
    /// 供应商响应不符合已接受的目录或合成合同。
    InvalidResponse,
    /// 供应商返回了非成功状态或明确的失败状态。
    ProviderFailed,
    /// HTTP/API 成功，但音频载荷缺失或格式非法，无法形成音频产物。
    InvalidAudio,
}

impl ProviderError {
    /// 稳定的 Machine JSON 错误码。
    ///
    /// `Transport` 失败归为 `SPEECH_PROVIDER_FAILED` 是**免费目录请求**的默认映射：目录
    /// 请求不计费，重试安全。计费的合成请求必须用 [`ProviderError::is_unknown`] 与
    /// [`ProviderError::is_artifact_missing`] 区分 `SPEECH_RESULT_UNKNOWN` 与
    /// `SPEECH_AUDIO_INVALID`，不能把不确定结果当成明确失败自动重放。
    pub const fn machine_code(&self) -> &'static str {
        match self {
            Self::MissingApiKey | Self::AuthenticationFailed => "SPEECH_AUTH_FAILED",
            Self::RateLimited => "SPEECH_RATE_LIMITED",
            Self::QuotaExhausted => "SPEECH_QUOTA_EXHAUSTED",
            Self::InvalidAudio => "SPEECH_AUDIO_INVALID",
            Self::Transport | Self::InvalidResponse | Self::ProviderFailed => {
                "SPEECH_PROVIDER_FAILED"
            }
        }
    }

    /// 短且不含秘密的原因码；只进入 stale warning 与 attempt history。
    pub const fn reason_code(&self) -> &'static str {
        match self {
            Self::MissingApiKey => "missing_api_key",
            Self::AuthenticationFailed => "authentication_failed",
            Self::RateLimited => "rate_limited",
            Self::QuotaExhausted => "quota_exhausted",
            Self::Transport => "transport_failed",
            Self::InvalidResponse => "invalid_response",
            Self::ProviderFailed => "provider_failed",
            Self::InvalidAudio => "invalid_audio",
        }
    }

    /// 是否代表「请求可能已到达供应商但结果不确定」：不得自动重放。
    pub const fn is_unknown(&self) -> bool {
        matches!(self, Self::Transport)
    }

    /// 是否代表「供应商成功但本地无法形成有效音频产物」。
    pub const fn is_artifact_missing(&self) -> bool {
        matches!(self, Self::InvalidAudio)
    }

    /// 是否代表「这是明确失败，不是不确定结果」：可以由用户显式重新发起。
    ///
    /// `QuotaExhausted` 在这里：请求已经到达供应商并被业务逻辑拒绝，供应商不会因为我们
    /// 重放而重复计费本次合成——它根本没开始合成。
    pub const fn is_definitive_failure(&self) -> bool {
        matches!(
            self,
            Self::RateLimited | Self::QuotaExhausted | Self::ProviderFailed | Self::InvalidResponse
        )
    }
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::MissingApiKey => {
                "speech provider authentication requires an API key in the configured environment variable"
            }
            Self::AuthenticationFailed => "speech provider authentication failed",
            Self::RateLimited => "speech provider rate-limited the request",
            Self::QuotaExhausted => {
                "the speech provider account has no remaining quota for this request"
            }
            Self::Transport => {
                "the speech provider request failed before a response was received"
            }
            Self::InvalidResponse => "speech provider returned a malformed response",
            Self::ProviderFailed => "speech provider rejected the request",
            Self::InvalidAudio => {
                "speech provider reported success but the synthesized audio payload is missing or not valid hexadecimal"
            }
        };
        f.write_str(message)
    }
}

/// 按 ID 查询单个音色的结果。
///
/// 不是所有渠道都能单个查：Fish Audio 有 `GET /model/{id}`，另外两家只能拉整份目录。
/// 用三个状态而不是 `Option`，是因为「不支持」与「没有这个音色」对用户是两件
/// 完全不同的事——前者是渠道能力限制，后者是 ID 错了。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceLookup {
    /// 该渠道不支持按 ID 查询单个音色。
    Unsupported,
    /// 供应商确实有这个音色。
    Found(CatalogVoice),
    /// 供应商明确表示没有（或存在但不可用）这个音色。
    Missing,
}

/// 一次成功合成后的音频字节与供应商用量/trace 元数据。
///
/// 这是供应商中立的成功形状：各家 adapter 负责把自己的响应翻译到这里。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SynthesisResponse {
    /// 严格 hex 解码后的音频字节；格式校验由产品层完成。
    pub audio_bytes: Vec<u8>,
    /// 供应商 trace ID；进入 receipt 与 attempt history，不含原文或密钥。
    pub trace_id: Option<String>,
    /// 供应商返回的实际用量字符数；只作记录，不当成最终账单。
    pub usage_characters: Option<u64>,
    /// 供应商声明的音频时长（毫秒）。
    pub audio_length: Option<u64>,
    /// 供应商声明的采样率。
    pub audio_sample_rate: Option<u32>,
    /// 供应商声明的声道数。
    pub audio_channel: Option<u32>,
    /// 供应商声明的音频格式。
    pub audio_format: Option<String>,
    /// 供应商声明的码率。
    pub audio_bitrate: Option<u32>,
}

/// 供应商失败刻意保持粗粒度：诊断信息不得回显 Authorization 头或不受信的响应体。
#[derive(Debug)]
pub enum VoiceCatalogError {
    /// 本地目录状态读不到或写不了。
    Storage(SpeechStoreError),
    /// 供应商请求或响应失败。
    Provider(ProviderError),
}

impl VoiceCatalogError {
    /// 稳定的 Machine JSON 错误码。
    pub const fn machine_code(&self) -> &'static str {
        match self {
            Self::Storage(_) => "SPEECH_STORAGE_UNAVAILABLE",
            Self::Provider(error) => error.machine_code(),
        }
    }

    /// 远程适配器失败时的供应商错误。
    pub fn provider_error(&self) -> Option<&ProviderError> {
        match self {
            Self::Storage(_) => None,
            Self::Provider(error) => Some(error),
        }
    }
}

impl From<SpeechStoreError> for VoiceCatalogError {
    fn from(error: SpeechStoreError) -> Self {
        Self::Storage(error)
    }
}

impl From<ProviderError> for VoiceCatalogError {
    fn from(error: ProviderError) -> Self {
        Self::Provider(error)
    }
}

impl std::fmt::Display for VoiceCatalogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Storage(error) => write!(f, "{error}"),
            Self::Provider(error) => write!(f, "{error}"),
        }
    }
}

#[derive(Debug)]
pub struct VoiceCatalogOutcome {
    /// 账号可见的目录条目。
    pub catalog: VoiceCatalog,
    /// 仅当最近一次刷新被请求或必须刷新且失败时为 true。
    pub stale: bool,
    /// 伴随 stale 回退或空目录的诚实 warning。
    pub warnings: Vec<SpeechWarning>,
}

/// 读取新鲜缓存，或通过注入的 fetcher 显式刷新。
///
/// 缓存文档不可读（缺失、损坏、schema 不匹配、读取失败）一律按“没有可用缓存”处理，
/// 不能在刷新前短路，否则 `--refresh` 会卡在损坏文件上。只有真的读到可用旧目录时，
/// 刷新失败才回退到 stale；否则如实返回供应商失败。
///
/// 注入的 future 是公开 mock 缝：测试可以覆盖缓存、stale 回退和供应商失败，
/// 而不把凭证或网络调用放进 store。
pub async fn load_or_refresh_voice_catalog<F, Fut>(
    store: &SpeechStore,
    provider: &str,
    now: DateTime<Utc>,
    force_refresh: bool,
    fetch: F,
) -> Result<VoiceCatalogOutcome, VoiceCatalogError>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<Vec<CatalogVoice>, ProviderError>>,
{
    // 损坏的缓存文档是死路：`--refresh` 的语义就是绕过缓存，而这些缓存本身已不可用。
    // 把它当成“没有可用缓存”，让刷新有机会原子替换掉它。
    let cached = match store.load_voice_catalog(provider) {
        Ok(catalog) => catalog,
        Err(_) => None,
    };
    if !force_refresh && cached.as_ref().is_some_and(|catalog| catalog.is_fresh(now)) {
        let catalog = cached.expect("fresh cache exists");
        let warnings = if catalog.voices.is_empty() {
            vec![SpeechWarning::empty_catalog()]
        } else {
            Vec::new()
        };
        return Ok(VoiceCatalogOutcome {
            catalog,
            stale: false,
            warnings,
        });
    }

    match fetch().await {
        Ok(voices) => {
            let mut catalog = VoiceCatalog {
                provider: provider.to_string(),
                fetched_at: now,
                voices,
            };
            catalog
                .validate()
                .map_err(|_| ProviderError::InvalidResponse)?;
            // 先落盘未合并的版本：目录文件只存「供应商返回了什么」。
            store.save_voice_catalog(&catalog)?;
            store.merge_custom_voices(&mut catalog);
            let warnings = if catalog.voices.is_empty() {
                vec![SpeechWarning::empty_catalog()]
            } else {
                Vec::new()
            };
            Ok(VoiceCatalogOutcome {
                catalog,
                stale: false,
                warnings,
            })
        }
        Err(error) => match cached {
            Some(catalog) => {
                let mut warnings = vec![SpeechWarning::stale_catalog(
                    catalog.fetched_at,
                    error.reason_code(),
                )];
                if catalog.voices.is_empty() {
                    warnings.push(SpeechWarning::empty_catalog());
                }
                Ok(VoiceCatalogOutcome {
                    warnings,
                    catalog,
                    stale: true,
                })
            }
            None => Err(VoiceCatalogError::Provider(error)),
        },
    }
}

/// Profile 校验用的只读目录来源。从不刷新，也不做网络 I/O；缺失或无效缓存保持不可用。
#[derive(Debug, Clone)]
pub struct CachedVoiceCatalogSource {
    store: SpeechStore,
}

impl CachedVoiceCatalogSource {
    /// 用现有 SpeechStore 构造缓存目录来源。
    pub fn new(store: SpeechStore) -> Self {
        Self { store }
    }
}

impl VoiceCatalogSource for CachedVoiceCatalogSource {
    fn current_catalog(&self, provider: &str) -> super::catalog::CatalogAvailability {
        match self.store.load_voice_catalog(provider) {
            Ok(Some(catalog)) => super::catalog::CatalogAvailability::Available(catalog),
            Ok(None) | Err(_) => super::catalog::CatalogAvailability::Unavailable,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::catalog::{CatalogAvailability, CatalogSourceType};
    use crate::speech::profile::SENSEAUDIO_PROVIDER;
    use crate::speech::store::SpeechStore;
    use crate::speech::CATALOG_FRESHNESS_HOURS;
    use chrono::{DateTime, Utc};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use tempfile::TempDir;

    #[test]
    fn provider_names_round_trip_and_reject_unknown() {
        for provider in SUPPORTED_PROVIDERS {
            assert_eq!(SpeechProvider::parse(provider.as_str()), Some(*provider));
        }
        assert_eq!(
            SpeechProvider::parse("  MiniMax "),
            Some(SpeechProvider::MiniMax)
        );
        assert_eq!(
            SpeechProvider::parse("SENSEAUDIO"),
            Some(SpeechProvider::SenseAudio)
        );
        assert_eq!(SpeechProvider::parse("elevenlabs"), None);
        assert_eq!(SpeechProvider::parse(""), None);
    }

    #[test]
    fn every_provider_has_a_distinct_default_key_env() {
        let mut names: Vec<&str> = SUPPORTED_PROVIDERS
            .iter()
            .map(|provider| provider.default_api_key_env())
            .collect();
        let total = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(
            names.len(),
            total,
            "provider default key env names must not collide"
        );
    }

    #[test]
    fn credential_kinds_use_distinct_default_key_envs() {
        // 两种凭证必须能各自指向不同的环境变量，否则「分别配置」在配置层就退化成同一个值。
        assert_ne!(
            CredentialKind::ApiPoints.default_api_key_env(),
            CredentialKind::Subscription.default_api_key_env()
        );
        assert_eq!(CredentialKind::default(), CredentialKind::ApiPoints);
        assert_eq!(
            CredentialKind::parse("subscription"),
            Some(CredentialKind::Subscription)
        );
        assert_eq!(
            CredentialKind::parse("API_POINTS"),
            Some(CredentialKind::ApiPoints)
        );
        assert_eq!(CredentialKind::parse("prepaid"), None);
    }

    #[test]
    fn only_minimax_offers_a_credential_choice() {
        assert!(!SpeechProvider::SenseAudio.supports_credential_selection());
        assert!(SpeechProvider::MiniMax.supports_credential_selection());
    }

    #[test]
    fn quota_exhaustion_is_definitive_and_never_unknown() {
        let quota = ProviderError::QuotaExhausted;
        assert_eq!(quota.machine_code(), "SPEECH_QUOTA_EXHAUSTED");
        assert_eq!(quota.reason_code(), "quota_exhausted");
        // 额度耗尽是明确拒绝，不是「结果不确定」：绝不能被当成需要等用户 --regenerate 的 Unknown。
        assert!(!quota.is_unknown());
        assert!(!quota.is_artifact_missing());
        assert!(quota.is_definitive_failure());
        // 计费失败绝不能被归到「免费目录请求」那条默认映射上。
        assert_ne!(quota.machine_code(), "SPEECH_PROVIDER_FAILED");
    }

    #[test]
    fn unknown_and_artifact_missing_stay_distinct_from_quota() {
        assert!(ProviderError::Transport.is_unknown());
        assert!(ProviderError::InvalidAudio.is_artifact_missing());
        assert!(!ProviderError::RateLimited.is_unknown());
        assert!(!ProviderError::InvalidAudio.is_unknown());
        assert!(!ProviderError::Transport.is_definitive_failure());
    }

    #[test]
    fn error_messages_never_name_a_specific_provider_or_leak_payloads() {
        // 错误文本是稳定合同：不得随 provider 变化，也不得回显响应体。
        for error in [
            ProviderError::MissingApiKey,
            ProviderError::AuthenticationFailed,
            ProviderError::RateLimited,
            ProviderError::QuotaExhausted,
            ProviderError::Transport,
            ProviderError::InvalidResponse,
            ProviderError::ProviderFailed,
            ProviderError::InvalidAudio,
        ] {
            let message = error.to_string();
            assert!(!message.contains("senseaudio"), "{message}");
            assert!(!message.contains("minimax"), "{message}");
        }
    }
    fn timestamp(value: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(value)
            .expect("timestamp")
            .with_timezone(&Utc)
    }

    fn store() -> (TempDir, SpeechStore) {
        let home = tempfile::tempdir().expect("home");
        let store = SpeechStore::from_home(home.path());
        (home, store)
    }

    /// 直接落一个原始缓存文档，用来模拟损坏或异构的本地状态。
    fn seed_catalog_document(store: &SpeechStore, body: &str) {
        let path = store.voice_catalog_path(SENSEAUDIO_PROVIDER);
        std::fs::create_dir_all(path.parent().expect("catalog directory")).expect("catalog dir");
        std::fs::write(path, body).expect("seed catalog document");
    }

    fn entry(
        source_type: CatalogSourceType,
        voice_id: &str,
        voice_name: &str,
        description: &[&str],
    ) -> CatalogVoice {
        CatalogVoice {
            source_type,
            voice_id: voice_id.to_string(),
            voice_name: voice_name.to_string(),
            emotion_label: None,
            style_label: None,
            description: description
                .iter()
                .map(|value| (*value).to_string())
                .collect(),
            created_time: Some("2026-09-11T00:00:00Z".to_string()),
        }
    }

    #[tokio::test]
    async fn an_empty_provider_catalog_is_valid_and_warns() {
        let (_home, store) = store();
        let now = timestamp("2026-09-11T12:00:00Z");

        let outcome =
            load_or_refresh_voice_catalog(&store, SENSEAUDIO_PROVIDER, now, false, || async {
                Ok(Vec::new())
            })
            .await
            .expect("empty catalog");

        assert!(!outcome.stale);
        assert!(outcome.catalog.voices.is_empty());
        assert_eq!(outcome.warnings.len(), 1);
        assert_eq!(outcome.warnings[0].code, SpeechWarning::EMPTY_CATALOG_CODE);
        assert_eq!(outcome.warnings[0].reason, "empty_catalog");
        assert!(outcome.warnings[0].message.contains("账号未返回音色"));
    }

    #[tokio::test]
    async fn fresh_cache_is_reused_without_calling_the_fetcher() {
        let (_home, store) = store();
        let now = timestamp("2026-09-11T12:00:00Z");
        let cached = VoiceCatalog {
            provider: SENSEAUDIO_PROVIDER.to_string(),
            fetched_at: now - chrono::Duration::hours(1),
            voices: vec![entry(
                CatalogSourceType::System,
                "cached",
                "Cached",
                &["平稳"],
            )],
        };
        store.save_voice_catalog(&cached).expect("cache");
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch_calls = Arc::clone(&calls);

        let outcome = load_or_refresh_voice_catalog(
            &store,
            SENSEAUDIO_PROVIDER,
            now,
            false,
            move || async move {
                fetch_calls.fetch_add(1, Ordering::SeqCst);
                Ok(vec![entry(
                    CatalogSourceType::System,
                    "network",
                    "Network",
                    &[],
                )])
            },
        )
        .await
        .expect("fresh cache");

        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(!outcome.stale);
        assert_eq!(outcome.catalog.voices[0].voice_id, "cached");
    }

    #[tokio::test]
    async fn explicit_refresh_bypasses_fresh_cache_and_replaces_it() {
        let (_home, store) = store();
        let now = timestamp("2026-09-11T12:00:00Z");
        let cached = VoiceCatalog {
            provider: SENSEAUDIO_PROVIDER.to_string(),
            fetched_at: now - chrono::Duration::hours(1),
            voices: vec![entry(CatalogSourceType::System, "cached", "Cached", &[])],
        };
        store.save_voice_catalog(&cached).expect("cache");

        let outcome =
            load_or_refresh_voice_catalog(&store, SENSEAUDIO_PROVIDER, now, true, || async {
                Ok(vec![entry(
                    CatalogSourceType::Cloned,
                    "refreshed",
                    "Refreshed",
                    &["账号提供"],
                )])
            })
            .await
            .expect("refresh");

        assert!(!outcome.stale);
        assert_eq!(outcome.catalog.fetched_at, now);
        assert_eq!(outcome.catalog.voices[0].voice_id, "refreshed");
        assert_eq!(
            store
                .load_voice_catalog(SENSEAUDIO_PROVIDER)
                .expect("load")
                .expect("cache")
                .voices[0]
                .voice_id,
            "refreshed"
        );
    }

    /// 损坏的缓存文档不能变成 `--refresh` 的死路。
    #[tokio::test]
    async fn a_corrupt_cache_document_is_repaired_by_an_explicit_refresh() {
        let (_home, store) = store();
        let now = timestamp("2026-09-11T12:00:00Z");
        seed_catalog_document(&store, "{ not a catalog");

        let outcome =
            load_or_refresh_voice_catalog(&store, SENSEAUDIO_PROVIDER, now, true, || async {
                Ok(vec![entry(
                    CatalogSourceType::System,
                    "repaired",
                    "Repaired",
                    &[],
                )])
            })
            .await
            .expect("refresh repairs the cache");

        assert!(!outcome.stale);
        assert_eq!(outcome.catalog.voices[0].voice_id, "repaired");
        assert_eq!(
            store
                .load_voice_catalog(SENSEAUDIO_PROVIDER)
                .expect("load")
                .expect("cache")
                .voices[0]
                .voice_id,
            "repaired"
        );
    }

    /// 缓存不可用且刷新失败时如实报告供应商失败，不把损坏文档当成权限证据。
    #[tokio::test]
    async fn a_corrupt_cache_with_a_failed_refresh_reports_the_provider_failure() {
        let (_home, store) = store();
        seed_catalog_document(&store, "{ not a catalog");

        let error = load_or_refresh_voice_catalog(
            &store,
            SENSEAUDIO_PROVIDER,
            timestamp("2026-09-11T12:00:00Z"),
            true,
            || async { Err(ProviderError::AuthenticationFailed) },
        )
        .await
        .expect_err("provider failure");

        assert_eq!(
            error.provider_error(),
            Some(&ProviderError::AuthenticationFailed)
        );
        assert!(error.to_string().contains("authentication"));
    }

    #[tokio::test]
    async fn refresh_failure_returns_timestamped_stale_fallback() {
        let (_home, store) = store();
        let now = timestamp("2026-09-12T12:00:00Z");
        let fetched_at = now - chrono::Duration::hours(CATALOG_FRESHNESS_HOURS + 1);
        let cached = VoiceCatalog {
            provider: SENSEAUDIO_PROVIDER.to_string(),
            fetched_at,
            voices: vec![entry(
                CatalogSourceType::System,
                "stale",
                "Stale",
                &["旧标签"],
            )],
        };
        store.save_voice_catalog(&cached).expect("cache");

        let outcome =
            load_or_refresh_voice_catalog(&store, SENSEAUDIO_PROVIDER, now, false, || async {
                Err(ProviderError::AuthenticationFailed)
            })
            .await
            .expect("stale fallback");

        assert!(outcome.stale);
        assert_eq!(outcome.catalog.fetched_at, fetched_at);
        assert_eq!(outcome.warnings[0].code, SpeechWarning::STALE_CATALOG_CODE);
        assert!(outcome.warnings[0]
            .message
            .contains(&fetched_at.to_rfc3339()));
        assert!(outcome.warnings[0]
            .message
            .contains("not current permission evidence"));
    }

    #[tokio::test]
    async fn provider_failure_without_a_cache_is_returned_without_sensitive_context() {
        let (_home, store) = store();
        let secret = "missing-cache-secret";
        let error = load_or_refresh_voice_catalog(
            &store,
            SENSEAUDIO_PROVIDER,
            timestamp("2026-09-11T12:00:00Z"),
            false,
            || async { Err(ProviderError::AuthenticationFailed) },
        )
        .await
        .expect_err("provider failure");

        assert_eq!(
            error.provider_error(),
            Some(&ProviderError::AuthenticationFailed)
        );
        assert!(!error.to_string().contains(secret));
    }

    #[test]
    fn cached_source_reads_the_same_catalog_used_by_the_voices_command() {
        let (_home, store) = store();
        let catalog = VoiceCatalog {
            provider: SENSEAUDIO_PROVIDER.to_string(),
            fetched_at: timestamp("2026-09-11T00:00:00Z"),
            voices: vec![entry(CatalogSourceType::System, "exact-id", "Exact", &[])],
        };
        store.save_voice_catalog(&catalog).expect("cache");
        let source = CachedVoiceCatalogSource::new(store);

        match source.current_catalog(SENSEAUDIO_PROVIDER) {
            CatalogAvailability::Available(value) => {
                assert_eq!(value.voices[0].voice_id, "exact-id")
            }
            other => panic!("expected cached catalog, got {other:?}"),
        }
    }

    #[test]
    #[test]
    fn timestamps_for_machine_warnings_are_stable() {
        assert_eq!(
            timestamp("2026-09-11T12:00:00.123Z").to_rfc3339(),
            "2026-09-11T12:00:00.123+00:00"
        );
    }
}
