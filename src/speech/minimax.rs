//! MiniMax 语音合成适配器：请求映射、响应解析与音色目录。
//!
//! 本模块拥有 MiniMax 特有的 HTTP 形状。与 SenseAudio 共用
//! [`crate::speech::provider`] 的中性错误与成功结果，因此产品层无需为第二家供应商改动。
//!
//! 官方契约（2026-10）：`POST {base}/v1/t2a_v2` 同步合成，`POST {base}/v1/get_voice`
//! 音色目录，两者都用 `Authorization: Bearer <key>`；订阅 Key 与按量计费 API Key 在
//! HTTP 层完全相同，差异只在计费侧，因此本模块**不区分**凭证种类。

use super::catalog::{CatalogSourceType, CatalogVoice};
use super::provider::{ProviderError, SynthesisResponse};
use crate::speech::audio::decode_audio_hex;
use reqwest::StatusCode;
use serde::Deserialize;
use std::env;
use std::time::Duration;

/// 非秘密的本地 endpoint 覆盖；只给合同测试和受控环境用。
pub const MINIMAX_API_BASE_URL_ENV: &str = "MINIMAX_API_BASE_URL";
/// 默认 MiniMax API origin。
pub const MINIMAX_DEFAULT_BASE_URL: &str = "https://api.minimax.cn";
const VOICE_LIST_PATH: &str = "/v1/get_voice";
/// 同步合成 endpoint。
const TTS_PATH: &str = "/v1/t2a_v2";

/// `base_resp.status_code`：请求结果正常。
const BASE_RESP_OK: i64 = 0;
/// `base_resp.status_code`：鉴权失败。
const BASE_RESP_AUTH_FAILED: i64 = 1004;
/// `base_resp.status_code`：触发限流。
const BASE_RESP_RATE_LIMITED: i64 = 1002;
/// `base_resp.status_code`：触发 TPM 限流。
const BASE_RESP_TPM_RATE_LIMITED: i64 = 1039;
/// `base_resp.status_code`：账户余额不足。
const BASE_RESP_INSUFFICIENT_BALANCE: i64 = 1008;
/// `base_resp.status_code`：超出 M Plan 资源限制（订阅额度用尽）。
const BASE_RESP_PLAN_QUOTA_EXHAUSTED: i64 = 2056;

/// 一次同步合成的 provider-safe 请求。字段已由产品层解析、校验并转义。
#[derive(Debug, Clone, PartialEq)]
pub struct MinimaxSynthesisRequest {
    /// 供应商模型，例如 `speech-2.8-hd`。
    pub model: String,
    /// 已插入控制标记守卫的 Speech Text；原文从不删除。
    pub text: String,
    /// 已解析的具体音色 ID。
    pub voice_id: String,
    /// 语速（`voice_setting.speed`）。
    pub speed: f64,
    /// 音量，映射为 `voice_setting.vol`。
    pub volume: f64,
    /// 声调（`voice_setting.pitch`）。
    pub pitch: i32,
    /// 音频格式（`audio_setting.format`）。
    pub audio_format: String,
    /// 采样率（`audio_setting.sample_rate`）。
    pub sample_rate: u32,
    /// 码率（`audio_setting.bitrate`）。
    pub bitrate: u32,
    /// 声道数（`audio_setting.channel`）。
    pub channel: u32,
}

impl From<&super::generate::SpeechSynthesisRequest> for MinimaxSynthesisRequest {
    /// provider-neutral 请求到 MiniMax 请求形状的映射。
    ///
    /// 数值映射与 SenseAudio 一致（百分之一 → 十进制、声道数原样透传），因此同一个
    /// Voice Profile 换渠道时，用户设定的语速/音量/音调含义不变。
    fn from(request: &super::generate::SpeechSynthesisRequest) -> Self {
        Self {
            model: request.model.clone(),
            text: request.text.clone(),
            voice_id: request.voice_id.clone(),
            speed: f64::from(request.speed_x100) / 100.0,
            volume: f64::from(request.volume_x100) / 100.0,
            pitch: request.pitch,
            audio_format: request.audio_format.clone(),
            sample_rate: request.sample_rate,
            bitrate: request.bitrate,
            channel: request.channel,
        }
    }
}

/// 显式 Voice Catalog 操作的 MiniMax 适配器。
#[derive(Clone)]
pub struct MinimaxClient {
    client: reqwest::Client,
    base_url: String,
    api_key_env: String,
}

impl std::fmt::Debug for MinimaxClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MinimaxClient")
            .field("base_url", &self.base_url)
            .field("api_key_env", &self.api_key_env)
            .finish_non_exhaustive()
    }
}

impl MinimaxClient {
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
            .timeout(Duration::from_secs(30))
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
        let base_url = env::var(MINIMAX_API_BASE_URL_ENV)
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| MINIMAX_DEFAULT_BASE_URL.to_string());
        Self::new(base_url, api_key_env)
    }

    /// 从显式的全部音色 endpoint 拉取账号可见目录。密钥只为这次请求读取，
    /// 永不进入错误值或返回的目录。
    pub async fn fetch_catalog(&self) -> Result<Vec<CatalogVoice>, ProviderError> {
        let api_key = read_api_key(&self.api_key_env)?;
        let url = format!("{}{}", self.base_url, VOICE_LIST_PATH);
        let response = self
            .client
            .post(url)
            .header("Authorization", format!("Bearer {api_key}"))
            .header("Content-Type", "application/json")
            .json(&serde_json::json!({ "voice_type": "all" }))
            .send()
            .await
            .map_err(|_| ProviderError::Transport)?;
        let status = response.status();
        let body = response
            .bytes()
            .await
            .map_err(|_| ProviderError::Transport)?;
        parse_voice_catalog_response(status.as_u16(), &body, Some(&api_key))
    }

    /// 发起一次同步合成请求。密钥只为这次请求读取，永不进入错误值或返回结果。
    ///
    /// 请求体固定为 `stream=false` 与已解析的具体 `voice_id` 和首版固定 MP3 音频规格。
    ///
    /// 首版**不发送** `emotion`/`language_boost`/`voice_modify`：官方说明模型会自动匹配
    /// 合适的情绪，而 `emotion` 取值与模型强耦合，纳入 Profile 会让「同一段文本换一个模型
    /// 就生成不出同身份 clip」。情感/风格在本渠道与 SenseAudio 一样只作展示标签。
    pub async fn synthesize(
        &self,
        request: &MinimaxSynthesisRequest,
    ) -> Result<SynthesisResponse, ProviderError> {
        let api_key = read_api_key(&self.api_key_env)?;
        let url = format!("{}{}", self.base_url, TTS_PATH);
        let payload = serde_json::json!({
            "model": request.model,
            "text": request.text,
            "stream": false,
            "voice_setting": {
                "voice_id": request.voice_id,
                "speed": request.speed,
                "vol": request.volume,
                "pitch": request.pitch,
            },
            "audio_setting": {
                "format": request.audio_format,
                "sample_rate": request.sample_rate,
                "bitrate": request.bitrate,
                "channel": request.channel,
            },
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
        let status = response.status();
        let body = response
            .bytes()
            .await
            .map_err(|_| ProviderError::Transport)?;
        parse_synthesis_response(status.as_u16(), &body, Some(&api_key))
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

fn reject_by_http_status(http_status: u16) -> Result<(), ProviderError> {
    if http_status == StatusCode::UNAUTHORIZED.as_u16() {
        return Err(ProviderError::AuthenticationFailed);
    }
    if http_status == StatusCode::TOO_MANY_REQUESTS.as_u16() {
        return Err(ProviderError::RateLimited);
    }
    if !(200..300).contains(&http_status) {
        return Err(ProviderError::ProviderFailed);
    }
    Ok(())
}

/// 把 MiniMax 的 `base_resp.status_code` 翻译成中性语义。
///
/// 这是本适配器相对 SenseAudio 唯一**新增**的映射职责：MiniMax 把鉴权失败、限流与
/// 额度耗尽都放在 HTTP 200 的 `base_resp` 里，不解析就会全部塌缩成一句「供应商拒绝」。
pub fn classify_base_resp(status_code: i64) -> Result<(), ProviderError> {
    match status_code {
        BASE_RESP_OK => Ok(()),
        BASE_RESP_AUTH_FAILED => Err(ProviderError::AuthenticationFailed),
        BASE_RESP_RATE_LIMITED | BASE_RESP_TPM_RATE_LIMITED => Err(ProviderError::RateLimited),
        // 余额不足与订阅额度用尽对用户是同一件事：换一种凭证或等额度刷新。
        BASE_RESP_INSUFFICIENT_BALANCE | BASE_RESP_PLAN_QUOTA_EXHAUSTED => {
            Err(ProviderError::QuotaExhausted)
        }
        _ => Err(ProviderError::ProviderFailed),
    }
}

/// 解析同步合成响应，不保留原始 JSON。这是给 fixture 和合同测试用的纯函数缝。
///
/// 处理顺序固定：密钥泄漏 → HTTP 状态 → envelope → `base_resp.status_code` →
/// `data.audio` 非空 → 严格 hex 解码 → 记录 trace 与用量。
pub fn parse_synthesis_response(
    http_status: u16,
    body: &[u8],
    secret: Option<&str>,
) -> Result<SynthesisResponse, ProviderError> {
    reject_if_secret_leaked(body, secret)?;
    reject_by_http_status(http_status)?;

    let response: MinimaxSynthesisResponse =
        serde_json::from_slice(body).map_err(|_| ProviderError::InvalidResponse)?;
    let base_resp = response.base_resp.ok_or(ProviderError::InvalidResponse)?;
    classify_base_resp(base_resp.status_code)?;

    let audio_hex = response
        .data
        .and_then(|data| data.audio)
        .filter(|audio| !audio.trim().is_empty())
        .ok_or(ProviderError::InvalidAudio)?;
    let audio_bytes = decode_audio_hex(&audio_hex).map_err(|_| ProviderError::InvalidAudio)?;

    let extra = response.extra_info;
    Ok(SynthesisResponse {
        audio_bytes,
        trace_id: response.trace_id.filter(|value| !value.trim().is_empty()),
        usage_characters: extra.as_ref().and_then(|info| info.usage_characters),
        audio_length: extra.as_ref().and_then(|info| info.audio_length),
        audio_sample_rate: extra.as_ref().and_then(|info| info.audio_sample_rate),
        audio_channel: extra.as_ref().and_then(|info| info.audio_channel),
        audio_format: extra
            .as_ref()
            .and_then(|info| info.audio_format.clone())
            .filter(|value| !value.trim().is_empty()),
        audio_bitrate: extra.as_ref().and_then(|info| info.bitrate),
    })
}

/// 解析音色目录响应，不保留原始 JSON。
pub fn parse_voice_catalog_response(
    http_status: u16,
    body: &[u8],
    secret: Option<&str>,
) -> Result<Vec<CatalogVoice>, ProviderError> {
    reject_if_secret_leaked(body, secret)?;
    reject_by_http_status(http_status)?;

    let response: MinimaxVoiceResponse =
        serde_json::from_slice(body).map_err(|_| ProviderError::InvalidResponse)?;
    let base_resp = response.base_resp.ok_or(ProviderError::InvalidResponse)?;
    classify_base_resp(base_resp.status_code)?;

    let mut voices = Vec::new();
    append_group(
        &mut voices,
        response.system_voice,
        CatalogSourceType::System,
        secret,
    )?;
    append_group(
        &mut voices,
        response.voice_cloning,
        CatalogSourceType::Cloned,
        secret,
    )?;
    append_group(
        &mut voices,
        response.voice_generation,
        CatalogSourceType::Generated,
        secret,
    )?;
    Ok(voices)
}

fn append_group(
    voices: &mut Vec<CatalogVoice>,
    entries: Option<Vec<MinimaxVoice>>,
    source_type: CatalogSourceType,
    secret: Option<&str>,
) -> Result<(), ProviderError> {
    for entry in entries.unwrap_or_default() {
        let voice_id = non_empty(Some(entry.voice_id)).ok_or(ProviderError::InvalidResponse)?;
        let voice_name = non_empty(entry.voice_name).unwrap_or_else(|| voice_id.clone());
        let description = entry.description.unwrap_or_default();
        if description.iter().any(|label| label.trim().is_empty())
            || secret.is_some_and(|secret| {
                [voice_id.as_str(), voice_name.as_str()]
                    .into_iter()
                    .chain(description.iter().map(String::as_str))
                    .chain(entry.created_time.as_deref())
                    .any(|value| value.contains(secret))
            })
        {
            return Err(ProviderError::InvalidResponse);
        }
        voices.push(CatalogVoice {
            source_type,
            voice_id,
            voice_name,
            // MiniMax 的目录不返回 emotion/style 标签：它的情感是请求参数而非目录属性。
            emotion_label: None,
            style_label: None,
            description,
            created_time: non_empty(entry.created_time),
        });
    }
    Ok(())
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.trim().is_empty())
}

#[derive(Debug, Deserialize)]
struct MinimaxSynthesisResponse {
    #[serde(default)]
    data: Option<MinimaxSynthesisData>,
    #[serde(default)]
    extra_info: Option<MinimaxExtraInfo>,
    #[serde(default)]
    trace_id: Option<String>,
    #[serde(default)]
    base_resp: Option<BaseResponse>,
}

#[derive(Debug, Deserialize)]
struct MinimaxSynthesisData {
    #[serde(default)]
    audio: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MinimaxExtraInfo {
    #[serde(default)]
    usage_characters: Option<u64>,
    #[serde(default)]
    audio_length: Option<u64>,
    #[serde(default)]
    audio_sample_rate: Option<u32>,
    #[serde(default)]
    audio_channel: Option<u32>,
    #[serde(default)]
    audio_format: Option<String>,
    #[serde(default)]
    bitrate: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct MinimaxVoiceResponse {
    #[serde(default)]
    system_voice: Option<Vec<MinimaxVoice>>,
    #[serde(default)]
    voice_cloning: Option<Vec<MinimaxVoice>>,
    #[serde(default)]
    voice_generation: Option<Vec<MinimaxVoice>>,
    #[serde(default)]
    base_resp: Option<BaseResponse>,
}

#[derive(Debug, Deserialize)]
struct MinimaxVoice {
    voice_id: String,
    #[serde(default)]
    voice_name: Option<String>,
    #[serde(default)]
    description: Option<Vec<String>>,
    #[serde(default)]
    created_time: Option<String>,
}

#[derive(Debug, Deserialize)]
struct BaseResponse {
    status_code: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "sk-test-key";

    fn body(payload: serde_json::Value) -> Vec<u8> {
        serde_json::to_vec(&payload).expect("json")
    }

    fn ok_synthesis(audio_hex: &str) -> serde_json::Value {
        serde_json::json!({
            "data": { "audio": audio_hex, "status": 2 },
            "extra_info": {
                "audio_length": 9900,
                "audio_sample_rate": 32000,
                "audio_size": 160323,
                "bitrate": 128000,
                "word_count": 52,
                "usage_characters": 26,
                "audio_format": "mp3",
                "audio_channel": 2
            },
            "trace_id": "01b8bf9bb7433cc75c18eee6cfa8fe21",
            "base_resp": { "status_code": 0, "status_msg": "success" }
        })
    }

    #[test]
    fn parses_a_documented_success_response() {
        let response =
            parse_synthesis_response(200, &body(ok_synthesis("494433")), None).expect("success");
        assert_eq!(response.audio_bytes, b"ID3");
        assert_eq!(
            response.trace_id.as_deref(),
            Some("01b8bf9bb7433cc75c18eee6cfa8fe21")
        );
        assert_eq!(response.usage_characters, Some(26));
        assert_eq!(response.audio_length, Some(9900));
        assert_eq!(response.audio_sample_rate, Some(32000));
        assert_eq!(response.audio_channel, Some(2));
        assert_eq!(response.audio_format.as_deref(), Some("mp3"));
        assert_eq!(response.audio_bitrate, Some(128_000));
    }

    #[test]
    fn business_level_failures_are_not_collapsed_into_a_generic_rejection() {
        // 这三个码都藏在 HTTP 200 里；不解析 base_resp 用户只会看到「供应商拒绝」。
        for (code, expected) in [
            (1004, ProviderError::AuthenticationFailed),
            (1002, ProviderError::RateLimited),
            (1039, ProviderError::RateLimited),
            (1008, ProviderError::QuotaExhausted),
            (2056, ProviderError::QuotaExhausted),
            (1001, ProviderError::ProviderFailed),
            (2013, ProviderError::ProviderFailed),
        ] {
            let payload = serde_json::json!({
                "base_resp": { "status_code": code, "status_msg": "denied" }
            });
            let error = parse_synthesis_response(200, &body(payload), None).expect_err("must fail");
            assert_eq!(error, expected, "base_resp {code}");
        }
    }

    #[test]
    fn quota_exhaustion_is_never_treated_as_an_unknown_result() {
        // 订阅额度用尽时供应商根本没开始合成，重放不会重复计费 —— 因此它必须是明确失败，
        // 不能落进 Transport 那条「结果不确定、只能等 --regenerate」的路径。
        let payload = serde_json::json!({
            "base_resp": { "status_code": 2056, "status_msg": "resource limit" }
        });
        let error = parse_synthesis_response(200, &body(payload), None).expect_err("quota");
        assert_eq!(error, ProviderError::QuotaExhausted);
        assert!(!error.is_unknown());
        assert!(error.is_definitive_failure());
        assert_eq!(error.machine_code(), "SPEECH_QUOTA_EXHAUSTED");
    }

    #[test]
    fn a_leaked_secret_in_the_response_is_rejected_before_anything_else() {
        // 供应商把 key 原样回显在错误信息里：此时即使 base_resp 正常也必须整体拒绝，
        // 否则这份响应会被当成成功结果缓存下来。
        let payload = ok_synthesis("494433");
        let payload = payload
            .to_string()
            .replace("01b8bf9bb7433cc75c18eee6cfa8fe21", SECRET);
        assert!(payload.contains(SECRET));
        let error =
            parse_synthesis_response(200, payload.as_bytes(), Some(SECRET)).expect_err("leak");
        assert_eq!(error, ProviderError::InvalidResponse);
    }

    #[test]
    fn success_without_usable_audio_is_an_artifact_problem_not_a_transport_problem() {
        for audio in [None, Some(""), Some("   "), Some("not-hex-at-all")] {
            let mut payload = ok_synthesis("494433");
            match audio {
                None => payload["data"] = serde_json::json!({ "status": 2 }),
                Some(audio) => payload["data"]["audio"] = serde_json::json!(audio),
            }
            let error = parse_synthesis_response(200, &body(payload), None).expect_err("no audio");
            assert_eq!(error, ProviderError::InvalidAudio, "audio {audio:?}");
            assert!(error.is_artifact_missing());
            assert!(!error.is_unknown());
        }
    }

    #[test]
    fn http_failures_are_classified_before_the_body_is_parsed() {
        // 供应商返回 HTML 错误页时也必须给出稳定的语义，而不是 JSON 解析错误。
        let error = parse_synthesis_response(401, b"<html>nope</html>", None).expect_err("401");
        assert_eq!(error, ProviderError::AuthenticationFailed);
        let error = parse_synthesis_response(429, b"slow down", None).expect_err("429");
        assert_eq!(error, ProviderError::RateLimited);
        let error = parse_synthesis_response(500, b"boom", None).expect_err("500");
        assert_eq!(error, ProviderError::ProviderFailed);
    }

    #[test]
    fn a_missing_envelope_is_invalid_not_a_bare_rejection() {
        let error = parse_synthesis_response(200, b"{}", None).expect_err("no base_resp");
        assert_eq!(error, ProviderError::InvalidResponse);
        let error = parse_synthesis_response(200, b"not json", None).expect_err("not json");
        assert_eq!(error, ProviderError::InvalidResponse);
    }

    #[test]
    fn parses_the_documented_voice_catalog_shape() {
        let payload = serde_json::json!({
            "system_voice": [
                { "voice_id": "male-qn-qingse", "voice_name": "青涩青年音色", "description": ["男声", "中文"] },
                { "voice_id": "Chinese (Mandarin)_Lyrical_Voice", "description": ["中文"] }
            ],
            "voice_cloning": [
                { "voice_id": "clone-1", "created_time": "2026-01-01" }
            ],
            "voice_generation": [],
            "base_resp": { "status_code": 0, "status_msg": "success" }
        });
        let voices = parse_voice_catalog_response(200, &body(payload), None).expect("catalog");
        assert_eq!(voices.len(), 3);

        assert_eq!(voices[0].source_type, CatalogSourceType::System);
        assert_eq!(voices[0].voice_id, "male-qn-qingse");
        assert_eq!(voices[0].voice_name, "青涩青年音色");
        assert_eq!(voices[0].description, vec!["男声", "中文"]);
        // 展示名缺失时退回音色 ID，绝不编造。
        assert_eq!(voices[1].voice_name, "Chinese (Mandarin)_Lyrical_Voice");
        assert_eq!(voices[2].source_type, CatalogSourceType::Cloned);
        assert_eq!(voices[2].created_time.as_deref(), Some("2026-01-01"));
        // MiniMax 目录不含情感/风格标签，不能伪造。
        assert!(voices.iter().all(|voice| voice.emotion_label.is_none()));
        assert!(voices.iter().all(|voice| voice.style_label.is_none()));
    }

    #[test]
    fn catalog_entries_missing_a_voice_id_invalidate_the_whole_document() {
        let payload = serde_json::json!({
            "system_voice": [{}],
            "base_resp": { "status_code": 0, "status_msg": "success" }
        });
        let error = parse_voice_catalog_response(200, &body(payload), None).expect_err("no id");
        assert_eq!(error, ProviderError::InvalidResponse);
    }

    #[test]
    fn a_secret_smuggled_into_a_catalog_label_is_rejected() {
        let payload = serde_json::json!({
            "system_voice": [{ "voice_id": "v1", "description": [SECRET] }],
            "base_resp": { "status_code": 0, "status_msg": "success" }
        });
        let error =
            parse_voice_catalog_response(200, &body(payload), Some(SECRET)).expect_err("leak");
        assert_eq!(error, ProviderError::InvalidResponse);
    }

    #[test]
    fn an_empty_catalog_is_a_valid_document() {
        let payload = serde_json::json!({
            "base_resp": { "status_code": 0, "status_msg": "success" }
        });
        let voices = parse_voice_catalog_response(200, &body(payload), None).expect("catalog");
        assert!(voices.is_empty());
    }

    #[test]
    fn client_construction_never_requires_the_key_to_be_present() {
        let client =
            MinimaxClient::new("https://example.invalid/", "TOTALLY_UNSET_KEY").expect("client");
        assert!(format!("{client:?}").contains("example.invalid"));
        assert!(!format!("{client:?}").contains("Bearer"));
        assert!(MinimaxClient::new("", "K").is_err());
    }
}
