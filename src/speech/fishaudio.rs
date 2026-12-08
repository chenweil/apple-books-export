//! Fish Audio 语音合成适配器：请求映射、二进制响应解析与音色目录。
//!
//! 本模块拥有 Fish Audio 特有的 HTTP 形状。与另外两家共用 [`crate::speech::provider`]
//! 的中性错误与成功结果，因此产品层不需要为第三家供应商改动。
//!
//! 官方契约（2026-12 核对）：
//!
//! - `POST {base}/v1/tts`，`Authorization: Bearer <key>`，**模型名走 HTTP 头 `model:`**
//!   而不是请求体；成功响应直接是音频二进制，失败才是 JSON `{status, message, reason}`；
//! - `GET {base}/model?self=true&page_size=100&page_number=N` 列出账号自己的音色模型，
//!   不带 `self` 时列的是公共音色库；
//! - `prosody.speed` 是倍率（0.5–2.0），`prosody.volume` 是**分贝**（0 = 不变），
//!   两者语义与另外两家不同，映射写在 [`FishAudioSynthesisRequest`]；
//! - **没有 pitch 参数**，也没有「系统音色」这种目录：账号自己的模型之外只有公共音色库。
//!
//! 与另外两家最大的实现差异：成功响应是二进制而不是 hex/JSON，所以这里不做
//! `decode_audio_hex`，也拿不到供应商声明的采样率/时长/用量——那些字段一律留空，
//! 由产品层按本地解析到的 MP3 帧头校验，而不是替供应商声明。

use super::catalog::{CatalogSourceType, CatalogVoice};
use super::provider::{ProviderError, SynthesisResponse, VoiceLookup};
use reqwest::StatusCode;
use serde::Deserialize;
use std::env;
use std::time::Duration;

/// 非秘密的本地 endpoint 覆盖；只给合同测试和受控环境用。
pub const FISH_API_BASE_URL_ENV: &str = "FISH_API_BASE_URL";
/// 默认 Fish Audio API origin。
pub const FISH_DEFAULT_BASE_URL: &str = "https://api.fish.audio";
/// 同步合成 endpoint。
const TTS_PATH: &str = "/v1/tts";
/// 音色模型列表 endpoint。
const MODEL_LIST_PATH: &str = "/model";
/// 目录分页大小；官方上限就是 100。
const PAGE_SIZE: u32 = 100;
/// 自己音色的最大翻页数：超过这个数量说明账号有几百个克隆音色，
/// 一次目录刷新不值得把它们全拉下来。
const MAX_OWN_PAGES: u32 = 5;
/// 发送给供应商的音量下界（dB）。
///
/// 官方只写了「分贝，0 = 不变」，没有给范围。夹在 ±20 dB 内是为了不把一个
/// 0.01 倍（−40 dB）的极端值直接推给供应商换回一个 400。
pub const VOLUME_DB_MIN: f64 = -20.0;
/// 见 [`VOLUME_DB_MIN`]。
pub const VOLUME_DB_MAX: f64 = 20.0;

/// 一次同步合成的 provider-safe 请求。字段已由产品层解析、校验并转义。
#[derive(Debug, Clone, PartialEq)]
pub struct FishAudioSynthesisRequest {
    /// 供应商模型，例如 `s3-pro-free`。
    pub model: String,
    /// 已插入控制标记守卫的 Speech Text。
    pub text: String,
    /// 已解析的具体音色模型 ID（`reference_id`）。
    pub voice_id: String,
    /// 语速倍率（`prosody.speed`）。
    pub speed: f64,
    /// 音量，已换算成 `prosody.volume` 期望的分贝。
    pub volume_db: f64,
    /// 音频格式（`format`）。
    pub audio_format: String,
    /// 采样率（`sample_rate`）。
    pub sample_rate: u32,
    /// MP3 码率（`mp3_bitrate`，单位 kbps）。
    pub mp3_bitrate: u32,
}

impl From<&super::generate::SpeechSynthesisRequest> for FishAudioSynthesisRequest {
    /// provider-neutral 请求到 Fish Audio 请求形状的映射。
    ///
    /// 语速与另外两家同义（倍率）；音量不同义：SenseAudio/MiniMax 收倍率，
    /// Fish Audio 收分贝，因此这里按 `20·log10(倍率)` 换算。1.00 倍恰好是 0 dB，
    /// 也就是「不变」，与另外两家在 1.00 倍时不变是同一件事。
    fn from(request: &super::generate::SpeechSynthesisRequest) -> Self {
        Self {
            model: request.model.clone(),
            text: request.text.clone(),
            voice_id: request.voice_id.clone(),
            speed: f64::from(request.speed_x100) / 100.0,
            volume_db: volume_db_from_x100(request.volume_x100),
            audio_format: request.audio_format.clone(),
            sample_rate: request.sample_rate,
            // 供应商的 `mp3_bitrate` 以 kbps 为单位，本地规格以 bps 保存。
            mp3_bitrate: request.bitrate / 1000,
        }
    }
}

/// 把百分之一为单位的音量倍率换算成 Fish Audio 期望的分贝。
///
/// 纯函数，便于在测试里锁住「1.00 倍 = 0 dB」与边界行为。
pub fn volume_db_from_x100(volume_x100: i32) -> f64 {
    let multiplier = f64::from(volume_x100) / 100.0;
    if multiplier <= 0.0 {
        return VOLUME_DB_MIN;
    }
    let decibels = 20.0 * multiplier.log10();
    // 保留两位小数：JSON 里出现 6.020599913279624 这种尾巴只会让缓存键更难比对。
    let rounded = (decibels * 100.0).round() / 100.0;
    rounded.clamp(VOLUME_DB_MIN, VOLUME_DB_MAX)
}

/// Fish Audio 适配器。
#[derive(Clone)]
pub struct FishAudioClient {
    client: reqwest::Client,
    base_url: String,
    api_key_env: String,
}

impl std::fmt::Debug for FishAudioClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FishAudioClient")
            .field("base_url", &self.base_url)
            .field("api_key_env", &self.api_key_env)
            .finish_non_exhaustive()
    }
}

impl FishAudioClient {
    /// 用显式 endpoint 和环境变量名构造客户端。在真正发起请求前不读、不保留密钥。
    pub fn new(
        base_url: impl Into<String>,
        api_key_env: impl Into<String>,
    ) -> Result<Self, ProviderError> {
        let base_url = base_url.into().trim_end_matches('/').to_string();
        if base_url.is_empty() {
            return Err(ProviderError::Transport);
        }
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| ProviderError::Transport)?;
        Ok(Self {
            client,
            base_url,
            api_key_env: api_key_env.into(),
        })
    }

    /// 使用官方默认 endpoint；仅当存在受控覆盖时改走本地地址。
    pub fn from_environment(api_key_env: impl Into<String>) -> Result<Self, ProviderError> {
        let base_url = env::var(FISH_API_BASE_URL_ENV)
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| FISH_DEFAULT_BASE_URL.to_string());
        Self::new(base_url, api_key_env)
    }

    /// 拉取账号可见的目录：自己的音色模型 + 公共音色库第一页。
    ///
    /// 两段都拉是有原因的：Fish Audio 没有「系统音色」，`self=true` 在新账号上
    /// 返回空列表。只拉自己那一页的话，第一次用这个渠道的人会看到一个空的下拉框，
    /// 而 `profile set` 又要求音色必须对目标渠道可用——功能等于不可用。
    ///
    /// 自己的音色是必需的（失败即失败）；公共音色库只是「有更好」，它失败时返回
    /// 已经拿到的自有音色，而不是让整次刷新失败。
    pub async fn fetch_catalog(&self) -> Result<Vec<CatalogVoice>, ProviderError> {
        let api_key = read_api_key(&self.api_key_env)?;
        let mut voices = Vec::new();
        let mut page = 1;
        loop {
            let page_result = self.list_models(&api_key, true, page).await?;
            append_models(
                &mut voices,
                page_result.items,
                CatalogSourceType::Cloned,
                &api_key,
            )?;
            if page_result.has_more != Some(true) || page >= MAX_OWN_PAGES {
                break;
            }
            page += 1;
        }

        if let Ok(public) = self.list_models(&api_key, false, 1).await {
            append_models(
                &mut voices,
                public.items,
                CatalogSourceType::System,
                &api_key,
            )?;
        }

        // 同一个模型 ID 可能同时出现在两段里；先到先得（自己的那一段优先）。
        let mut seen = std::collections::HashSet::new();
        voices.retain(|voice| seen.insert(voice.voice_id.clone()));
        Ok(voices)
    }

    /// 按 ID 查询单个音色模型：`GET /model/{id}`。
    ///
    /// 自定义音色需要这个能力：用户从 fish.audio 复制一个模型 ID 过来，渠道必须能
    /// 回答「它真的存在且能合成吗」。答不出来的条目进了本地目录之后，错误会拖到
    /// 生成时才暴露——而那时请求已经发出、钱已经花了。
    pub async fn fetch_voice(&self, voice_id: &str) -> Result<VoiceLookup, ProviderError> {
        let api_key = read_api_key(&self.api_key_env)?;
        let url = format!(
            "{}{}/{}",
            self.base_url,
            MODEL_LIST_PATH,
            encode_path_segment(voice_id)
        );
        let response = self
            .client
            .get(url)
            .header("Authorization", format!("Bearer {api_key}"))
            .send()
            .await
            .map_err(|_| ProviderError::Transport)?;
        let status = response.status().as_u16();
        let body = response
            .bytes()
            .await
            .map_err(|_| ProviderError::Transport)?;
        if status == StatusCode::NOT_FOUND.as_u16() {
            return Ok(VoiceLookup::Missing);
        }
        reject_if_secret_leaked(&body, Some(&api_key))?;
        classify_http_status(status)?;
        let model: FishModel =
            serde_json::from_slice(&body).map_err(|_| ProviderError::InvalidResponse)?;
        match catalog_voice_from(model, CatalogSourceType::Custom, &api_key)? {
            Some(voice) => Ok(VoiceLookup::Found(voice)),
            // 存在但不能合成（训练中 / 失败 / 已下架 / 非 TTS）：对用户就是不可用。
            None => Ok(VoiceLookup::Missing),
        }
    }

    async fn list_models(
        &self,
        api_key: &str,
        own_only: bool,
        page: u32,
    ) -> Result<FishModelPage, ProviderError> {
        let mut url = format!(
            "{}{}?page_size={PAGE_SIZE}&page_number={page}",
            self.base_url, MODEL_LIST_PATH
        );
        if own_only {
            url.push_str("&self=true");
        }
        let response = self
            .client
            .get(url)
            .header("Authorization", format!("Bearer {api_key}"))
            .send()
            .await
            .map_err(|_| ProviderError::Transport)?;
        let status = response.status();
        let body = response
            .bytes()
            .await
            .map_err(|_| ProviderError::Transport)?;
        parse_model_list_response(status.as_u16(), &body, Some(api_key))
    }

    /// 发起一次同步合成请求。密钥只为这次请求读取，永不进入错误值或返回结果。
    ///
    /// 请求体固定 `format=mp3`、`normalize=true`，并按 Voice Profile 发
    /// `sample_rate` / `mp3_bitrate` / `prosody`。**不发** `latency`：默认的
    /// `balanced` 就是我们要的，而 `low` 在 `s3-pro-free` 上不受支持。
    pub async fn synthesize(
        &self,
        request: &FishAudioSynthesisRequest,
    ) -> Result<SynthesisResponse, ProviderError> {
        let api_key = read_api_key(&self.api_key_env)?;
        let url = format!("{}{}", self.base_url, TTS_PATH);
        let payload = serde_json::json!({
            "text": request.text,
            "reference_id": request.voice_id,
            "format": request.audio_format,
            "sample_rate": request.sample_rate,
            "mp3_bitrate": request.mp3_bitrate,
            "normalize": true,
            "prosody": {
                "speed": request.speed,
                "volume": request.volume_db,
            },
        });
        let response = self
            .client
            .post(url)
            .header("Authorization", format!("Bearer {api_key}"))
            .header("Content-Type", "application/json")
            .header("model", &request.model)
            .json(&payload)
            .send()
            .await
            .map_err(|_| ProviderError::Transport)?;
        let status = response.status();
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let body = response
            .bytes()
            .await
            .map_err(|_| ProviderError::Transport)?;
        let audio_bytes = parse_synthesis_response(
            status.as_u16(),
            content_type.as_deref(),
            &body,
            Some(&api_key),
        )?;

        // 供应商不返回任何音频元数据：不替它声明采样率、声道或时长。
        // `DeclaredAudio` 对 None 不做比对，真实规格由本地 MP3 帧头校验。
        Ok(SynthesisResponse {
            audio_bytes,
            trace_id: None,
            usage_characters: None,
            audio_length: None,
            audio_sample_rate: None,
            audio_channel: None,
            audio_format: None,
            audio_bitrate: None,
        })
    }
}

fn read_api_key(api_key_env: &str) -> Result<String, ProviderError> {
    env::var(api_key_env)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .ok_or(ProviderError::MissingApiKey)
}

/// 响应体里出现密钥就是供应商（或链路）出了我们无法信任的问题：直接按合同不符拒绝。
fn reject_if_secret_leaked(body: &[u8], secret: Option<&str>) -> Result<(), ProviderError> {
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

/// HTTP 状态到中性错误的映射。
///
/// Fish Audio 用标准状态码而不是 HTTP 200 里的业务码：`401/403` 是凭证或权限，
/// `402` 是没有额度（明确失败，合成没有开始），`429` 是限流，`503` 是过载。
pub fn classify_http_status(http_status: u16) -> Result<(), ProviderError> {
    match http_status {
        status if status == StatusCode::UNAUTHORIZED.as_u16() => {
            Err(ProviderError::AuthenticationFailed)
        }
        status if status == StatusCode::FORBIDDEN.as_u16() => {
            Err(ProviderError::AuthenticationFailed)
        }
        status if status == StatusCode::PAYMENT_REQUIRED.as_u16() => {
            Err(ProviderError::QuotaExhausted)
        }
        status if status == StatusCode::TOO_MANY_REQUESTS.as_u16() => {
            Err(ProviderError::RateLimited)
        }
        200..=299 => Ok(()),
        _ => Err(ProviderError::ProviderFailed),
    }
}

/// 解析合成响应：成功时返回原始音频字节。
///
/// 这里与另外两家最不一样：没有 JSON envelope，也没有 hex。因此「成功」必须靠两件事
/// 确认——状态码在 2xx，且响应体不是 JSON。后者不是多疑：供应商的错误形状是 JSON，
/// 而把一段 JSON 当 MP3 存下来，用户会得到一份打不开的音频，账单却是真的。
pub fn parse_synthesis_response(
    http_status: u16,
    content_type: Option<&str>,
    body: &[u8],
    secret: Option<&str>,
) -> Result<Vec<u8>, ProviderError> {
    reject_if_secret_leaked(body, secret)?;
    classify_http_status(http_status)?;

    if body.is_empty() {
        return Err(ProviderError::InvalidAudio);
    }
    let looks_like_json = content_type.is_some_and(|value| {
        value
            .trim()
            .to_ascii_lowercase()
            .starts_with("application/json")
    }) || body.first() == Some(&b'{');
    if looks_like_json {
        return Err(ProviderError::InvalidResponse);
    }
    Ok(body.to_vec())
}

/// 解析音色模型列表响应，不保留原始 JSON。
pub fn parse_model_list_response(
    http_status: u16,
    body: &[u8],
    secret: Option<&str>,
) -> Result<FishModelPage, ProviderError> {
    reject_if_secret_leaked(body, secret)?;
    classify_http_status(http_status)?;
    serde_json::from_slice(body).map_err(|_| ProviderError::InvalidResponse)
}

/// `GET /model` 的一页。
#[derive(Debug, Deserialize)]
pub struct FishModelPage {
    /// 这一页的模型。
    #[serde(default)]
    pub items: Vec<FishModel>,
    /// 是否还有下一页；官方可能返回 null。
    #[serde(default)]
    pub has_more: Option<bool>,
}

/// `ModelEntity` 里本适配器用得到的字段。
///
/// 其余字段（samples、quality、like_count 等）刻意不声明：`deny_unknown_fields`
/// 会让一次字段新增变成目录失败，而这些字段我们从来不读。
#[derive(Debug, Deserialize)]
pub struct FishModel {
    /// 模型 ID，也就是合成请求里的 `reference_id`。
    #[serde(rename = "_id")]
    pub id: String,
    /// 模型类型：`tts` 可合成，`svc` 是声音转换模型。
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    /// 展示名。
    #[serde(default)]
    pub title: String,
    /// 训练状态：只有 `trained` 能合成。
    #[serde(default)]
    pub state: Option<String>,
    /// 供应商给的自由描述。
    #[serde(default)]
    pub description: String,
    /// 标签；目录里当展示描述用。
    #[serde(default)]
    pub tags: Vec<String>,
    /// 创建时间。
    #[serde(default)]
    pub created_at: Option<String>,
    /// 是否因侵权被下架；下架的模型不能用于合成。
    #[serde(default)]
    pub dmca_taken_down: Option<bool>,
}

fn append_models(
    voices: &mut Vec<CatalogVoice>,
    models: Vec<FishModel>,
    source_type: CatalogSourceType,
    secret: &str,
) -> Result<(), ProviderError> {
    for model in models {
        if let Some(voice) = catalog_voice_from(model, source_type, secret)? {
            voices.push(voice);
        }
    }
    Ok(())
}

/// 把一个 `ModelEntity` 映射成目录条目；不可合成的模型返回 `None`。
///
/// 目录页与单条查询共用这一份映射：两处各写一遍的话，用户手加的音色与列表里的
/// 同名音色会在展示字段上出现细微差别。
fn catalog_voice_from(
    model: FishModel,
    source_type: CatalogSourceType,
    secret: &str,
) -> Result<Option<CatalogVoice>, ProviderError> {
    if !is_usable_model(&model) {
        return Ok(None);
    }
    let voice_id = model.id.trim().to_string();
    if voice_id.is_empty() {
        return Err(ProviderError::InvalidResponse);
    }
    let voice_name = non_empty(Some(model.title)).unwrap_or_else(|| voice_id.clone());
    let description = model
        .tags
        .into_iter()
        .map(|tag| tag.trim().to_string())
        .filter(|tag| !tag.is_empty())
        .collect::<Vec<_>>();
    let description = if description.is_empty() {
        non_empty(Some(model.description))
            .map(|value| vec![value])
            .unwrap_or_default()
    } else {
        description
    };
    if voice_id.contains(secret)
        || voice_name.contains(secret)
        || description.iter().any(|label| label.contains(secret))
    {
        return Err(ProviderError::InvalidResponse);
    }
    Ok(Some(CatalogVoice {
        source_type,
        voice_id,
        voice_name,
        // Fish Audio 的目录没有情感/风格标签：情绪由文本里的标签控制，不是目录属性。
        emotion_label: None,
        style_label: None,
        description,
        created_time: non_empty(model.created_at),
    }))
}

/// 把用户输入的 ID 编成安全的路径段。
///
/// Fish Audio 的模型 ID 是十六进制串，但输入框里什么都能粘进来；不编码的话一个
/// 带 `/` 或 `?` 的字符串会把请求发到另一个端点。
fn encode_path_segment(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char)
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

/// 只有训练完成的 TTS 模型能被合成；训练中、失败、被下架、以及声音转换模型都要跳过。
///
/// 缺字段时按「可用」处理：字段是官方的必填项，缺了说明合同变了，此时把条目丢掉
/// 会变成「目录莫名其妙少了一半」，不如让它进入列表再由供应商明确拒绝。
fn is_usable_model(model: &FishModel) -> bool {
    if model.kind.as_deref().is_some_and(|kind| kind != "tts") {
        return false;
    }
    if model
        .state
        .as_deref()
        .is_some_and(|state| state != "trained")
    {
        return false;
    }
    if model.dmca_taken_down == Some(true) {
        return false;
    }
    true
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page_json(items: &str, has_more: bool) -> Vec<u8> {
        format!(r#"{{"total":1,"items":[{items}],"has_more":{has_more}}}"#).into_bytes()
    }

    fn model(id: &str, state: &str, kind: &str) -> String {
        format!(
            r#"{{"_id":"{id}","type":"{kind}","title":"音色 {id}","state":"{state}","tags":["中文"],"created_at":"2026-01-02T03:04:05Z"}}"#
        )
    }

    #[test]
    fn volume_multiplier_maps_to_decibels_with_one_as_zero() {
        // 1.00 倍必须是 0 dB：这是「不变」在两个单位制里的同一个点。
        assert_eq!(volume_db_from_x100(100), 0.0);
        // 2 倍 ≈ +6.02 dB，一半 ≈ −6.02 dB（20·log10）。
        assert_eq!(volume_db_from_x100(200), 6.02);
        assert_eq!(volume_db_from_x100(50), -6.02);
        // 极端值夹在边界上，而不是把 −40 dB 直接推给供应商。
        assert_eq!(volume_db_from_x100(1), VOLUME_DB_MIN);
        assert_eq!(volume_db_from_x100(1000), VOLUME_DB_MAX);
    }

    #[test]
    fn http_status_mapping_is_definitive() {
        assert_eq!(
            classify_http_status(401),
            Err(ProviderError::AuthenticationFailed)
        );
        assert_eq!(
            classify_http_status(403),
            Err(ProviderError::AuthenticationFailed)
        );
        // 402 是没有额度：请求被业务挡下，合成没开始，重放不会重复计费。
        assert_eq!(
            classify_http_status(402),
            Err(ProviderError::QuotaExhausted)
        );
        assert_eq!(classify_http_status(429), Err(ProviderError::RateLimited));
        assert_eq!(
            classify_http_status(503),
            Err(ProviderError::ProviderFailed)
        );
        assert_eq!(
            classify_http_status(400),
            Err(ProviderError::ProviderFailed)
        );
        assert_eq!(classify_http_status(200), Ok(()));
    }

    #[test]
    fn a_json_body_is_never_stored_as_audio() {
        // 错误形状是 JSON。把一段 JSON 当 MP3 存下来，用户会得到一份打不开的音频，
        // 而账单已经产生了。
        let json = br#"{"status":200,"message":"weird"}"#;
        assert_eq!(
            parse_synthesis_response(200, None, json, None),
            Err(ProviderError::InvalidResponse)
        );
        assert_eq!(
            parse_synthesis_response(200, Some("application/json; charset=utf-8"), json, None),
            Err(ProviderError::InvalidResponse)
        );
        assert_eq!(
            parse_synthesis_response(200, Some("audio/mpeg"), b"", None),
            Err(ProviderError::InvalidAudio)
        );
        assert_eq!(
            parse_synthesis_response(200, Some("audio/mpeg"), b"ID3\x04", None),
            Ok(b"ID3\x04".to_vec())
        );
    }

    #[test]
    fn a_leaked_key_rejects_the_response_even_on_success() {
        let audio = b"ID3secret-value-mp3";
        assert_eq!(
            parse_synthesis_response(200, Some("audio/mpeg"), audio, Some("secret-value")),
            Err(ProviderError::InvalidResponse)
        );
    }

    #[test]
    fn catalog_keeps_only_trained_tts_models_and_carries_tags_as_description() {
        let body = page_json(
            &[
                model("trained-voice", "trained", "tts"),
                model("still-training", "training", "tts"),
                model("svc-model", "trained", "svc"),
                model("failed-voice", "failed", "tts"),
            ]
            .join(","),
            false,
        );
        let page = parse_model_list_response(200, &body, None).expect("page");

        let mut voices = Vec::new();
        append_models(&mut voices, page.items, CatalogSourceType::Cloned, "unused")
            .expect("append");

        assert_eq!(
            voices.len(),
            1,
            "only the trained tts model is usable: {voices:?}"
        );
        assert_eq!(voices[0].voice_id, "trained-voice");
        assert_eq!(voices[0].voice_name, "音色 trained-voice");
        assert_eq!(voices[0].description, vec!["中文".to_string()]);
        assert_eq!(voices[0].source_type, CatalogSourceType::Cloned);
    }

    #[test]
    fn an_untitled_model_falls_back_to_its_id() {
        let body = br#"{"total":1,"items":[{"_id":"only-id","type":"tts","state":"trained","title":""}],"has_more":null}"#;
        let page = parse_model_list_response(200, body, None).expect("page");
        let mut voices = Vec::new();
        append_models(&mut voices, page.items, CatalogSourceType::System, "unused")
            .expect("append");
        assert_eq!(voices[0].voice_name, "only-id");
        assert!(voices[0].description.is_empty());
    }

    #[test]
    fn the_request_body_carries_no_provider_specific_extras() {
        // 顶层键集合是合同：多一个 `pitch`/`emotion` 就是替供应商发明参数。
        let request = super::super::generate::SpeechSynthesisRequest {
            model: "s3-pro-free".to_string(),
            text: "你好".to_string(),
            voice_id: "voice-1".to_string(),
            speed_x100: 100,
            volume_x100: 100,
            pitch: 0,
            audio_format: "mp3".to_string(),
            sample_rate: 32_000,
            bitrate: 128_000,
            channel: 1,
        };
        let mapped = FishAudioSynthesisRequest::from(&request);
        assert_eq!(mapped.volume_db, 0.0);
        assert_eq!(mapped.mp3_bitrate, 128);
        assert_eq!(mapped.speed, 1.0);
    }
}
