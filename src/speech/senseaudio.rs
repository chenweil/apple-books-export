//! SenseAudio 适配器：只拥有这家供应商特有的 HTTP 形状。
//!
//! 目录缓存 use case 与供应商中立的错误/结果类型在
//! [`crate::speech::provider`]，因此第二家供应商不需要复制它们。

use super::catalog::{CatalogSourceType, CatalogVoice};
use super::provider::{ProviderError, SynthesisResponse};
use reqwest::StatusCode;
use serde::Deserialize;
use std::env;
use std::time::Duration;

/// 非秘密的本地 endpoint 覆盖；只给合同测试和受控环境用。
pub const SENSEAUDIO_API_BASE_URL_ENV: &str = "SENSEAUDIO_API_BASE_URL";
/// 默认 SenseAudio API origin。
pub const SENSEAUDIO_DEFAULT_BASE_URL: &str = "https://api.senseaudio.cn";
const VOICE_LIST_PATH: &str = "/v1/get_voice";
/// 同步合成 endpoint。
const TTS_PATH: &str = "/v1/t2a_v2";

/// 显式 Voice Catalog 操作的 SenseAudio 适配器。
///
/// 目录与合成各持一份副本：两者都只为单次请求读取密钥，互相不共享已解析的 secret。
#[derive(Clone)]
pub struct SenseAudioClient {
    client: reqwest::Client,
    base_url: String,
    api_key_env: String,
}

impl std::fmt::Debug for SenseAudioClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SenseAudioClient")
            .field("base_url", &self.base_url)
            .field("api_key_env", &self.api_key_env)
            .finish_non_exhaustive()
    }
}

impl SenseAudioClient {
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

    /// 使用文档默认 endpoint；仅当存在受控覆盖时改走本地地址。
    pub fn from_environment(api_key_env: impl Into<String>) -> Result<Self, ProviderError> {
        let base_url = env::var(SENSEAUDIO_API_BASE_URL_ENV)
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| SENSEAUDIO_DEFAULT_BASE_URL.to_string());
        Self::new(base_url, api_key_env)
    }

    /// 从显式的全部音色 endpoint 拉取账号可见目录。密钥只为这次请求读取，
    /// 永不进入错误值或返回的目录。
    pub async fn fetch_catalog(&self) -> Result<Vec<CatalogVoice>, ProviderError> {
        let api_key = env::var(&self.api_key_env)
            .ok()
            .filter(|value| !value.trim().is_empty())
            .ok_or(ProviderError::MissingApiKey)?;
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

        if status == StatusCode::UNAUTHORIZED {
            return Err(ProviderError::AuthenticationFailed);
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(ProviderError::RateLimited);
        }
        if !status.is_success() {
            return Err(ProviderError::ProviderFailed);
        }
        parse_voice_catalog_response_with_secret(status.as_u16(), &body, Some(&api_key))
    }

    /// 发起一次同步合成请求。密钥只为这次请求读取，永不进入错误值或返回结果。
    ///
    /// 请求体固定为 ADR 0007 的形状：`stream=false`、已解析的具体 `voice_id` 与首版固定
    /// MP3 音频规格。情感/风格展示标签不进入请求；真正影响声音的是 `voice_id`。
    pub async fn synthesize(
        &self,
        request: &SynthesisRequest,
    ) -> Result<SynthesisResponse, ProviderError> {
        let api_key = env::var(&self.api_key_env)
            .ok()
            .filter(|value| !value.trim().is_empty())
            .ok_or(ProviderError::MissingApiKey)?;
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

        if status == StatusCode::UNAUTHORIZED {
            return Err(ProviderError::AuthenticationFailed);
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(ProviderError::RateLimited);
        }
        if !status.is_success() {
            return Err(ProviderError::ProviderFailed);
        }
        parse_synthesis_response(status.as_u16(), &body, Some(&api_key))
    }
}

/// 一次同步合成的 provider-safe 请求。字段已由产品层解析、校验并转义。
#[derive(Debug, Clone, PartialEq)]
pub struct SynthesisRequest {
    /// 供应商模型。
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

/// 解析同步合成响应，不保留原始 JSON。这是给 fixture 和合同测试用的纯函数缝。
///
/// 处理顺序固定（实施 spec 8.2）：HTTP 状态 → envelope → `base_resp.status_code == 0` →
/// `data.audio` 非空 → 严格 hex 解码 → 记录 trace 与用量。
pub fn parse_synthesis_response(
    http_status: u16,
    body: &[u8],
    secret: Option<&str>,
) -> Result<SynthesisResponse, ProviderError> {
    if let Some(secret) = secret.filter(|secret| !secret.is_empty()) {
        if body
            .windows(secret.len())
            .any(|window| window == secret.as_bytes())
        {
            return Err(ProviderError::InvalidResponse);
        }
    }
    if http_status == StatusCode::UNAUTHORIZED.as_u16() {
        return Err(ProviderError::AuthenticationFailed);
    }
    if http_status == StatusCode::TOO_MANY_REQUESTS.as_u16() {
        return Err(ProviderError::RateLimited);
    }
    if !(200..300).contains(&http_status) {
        return Err(ProviderError::ProviderFailed);
    }

    let response: SenseAudioSynthesisResponse =
        serde_json::from_slice(body).map_err(|_| ProviderError::InvalidResponse)?;
    let base_resp = response.base_resp.ok_or(ProviderError::InvalidResponse)?;
    if base_resp.status_code != 0 {
        return Err(ProviderError::ProviderFailed);
    }
    let audio_hex = response
        .data
        .and_then(|data| data.audio)
        .filter(|audio| !audio.trim().is_empty())
        .ok_or(ProviderError::InvalidAudio)?;
    let audio_bytes = crate::speech::audio::decode_audio_hex(&audio_hex)
        .map_err(|_| ProviderError::InvalidAudio)?;

    let trace_id = response.trace_id.filter(|value| !value.trim().is_empty());
    let extra = response.extra_info;
    Ok(SynthesisResponse {
        audio_bytes,
        trace_id,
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

#[derive(Debug, Deserialize)]
struct SenseAudioSynthesisResponse {
    #[serde(default)]
    data: Option<SenseAudioSynthesisData>,
    #[serde(default)]
    extra_info: Option<SenseAudioExtraInfo>,
    #[serde(default)]
    trace_id: Option<String>,
    #[serde(default)]
    base_resp: Option<BaseResponse>,
}

#[derive(Debug, Deserialize)]
struct SenseAudioSynthesisData {
    #[serde(default)]
    audio: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SenseAudioExtraInfo {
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

/// 解析成功或失败的供应商响应，不保留原始 JSON。这是给 fixture 和合同测试用的纯函数缝。
pub fn parse_voice_catalog_response(
    http_status: u16,
    body: &[u8],
) -> Result<Vec<CatalogVoice>, ProviderError> {
    parse_voice_catalog_response_with_secret(http_status, body, None)
}

fn parse_voice_catalog_response_with_secret(
    http_status: u16,
    body: &[u8],
    secret: Option<&str>,
) -> Result<Vec<CatalogVoice>, ProviderError> {
    if let Some(secret) = secret.filter(|secret| !secret.is_empty()) {
        if body
            .windows(secret.len())
            .any(|window| window == secret.as_bytes())
        {
            return Err(ProviderError::InvalidResponse);
        }
    }
    if http_status == StatusCode::UNAUTHORIZED.as_u16() {
        return Err(ProviderError::AuthenticationFailed);
    }
    if http_status == StatusCode::TOO_MANY_REQUESTS.as_u16() {
        return Err(ProviderError::RateLimited);
    }
    if !(200..300).contains(&http_status) {
        return Err(ProviderError::ProviderFailed);
    }

    let response: SenseAudioVoiceResponse =
        serde_json::from_slice(body).map_err(|_| ProviderError::InvalidResponse)?;
    let base_resp = response.base_resp.ok_or(ProviderError::InvalidResponse)?;
    if base_resp.status_code != 0 {
        return Err(ProviderError::ProviderFailed);
    }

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
    entries: Option<Vec<SenseAudioVoice>>,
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
                    .chain(entry.emotion_label.as_deref())
                    .chain(entry.style_label.as_deref())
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
            emotion_label: non_empty(entry.emotion_label),
            style_label: non_empty(entry.style_label),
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
struct SenseAudioVoiceResponse {
    #[serde(default)]
    system_voice: Option<Vec<SenseAudioVoice>>,
    #[serde(default)]
    voice_cloning: Option<Vec<SenseAudioVoice>>,
    #[serde(default)]
    voice_generation: Option<Vec<SenseAudioVoice>>,
    #[serde(default)]
    base_resp: Option<BaseResponse>,
}

#[derive(Debug, Deserialize)]
struct SenseAudioVoice {
    voice_id: String,
    #[serde(default)]
    voice_name: Option<String>,
    #[serde(default, alias = "emotion")]
    emotion_label: Option<String>,
    #[serde(default, alias = "style")]
    style_label: Option<String>,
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
    use crate::speech::catalog::CatalogAvailability;
    use crate::speech::provider::{CachedVoiceCatalogSource, load_or_refresh_voice_catalog};
    use crate::speech::profile::SENSEAUDIO_PROVIDER;
    use crate::speech::CATALOG_FRESHNESS_HOURS;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use tempfile::TempDir;

    #[test]
    fn parser_preserves_all_account_response_groups_and_metadata() {
        let body = br#"{
          "system_voice": [{
            "voice_id": "system-voice",
            "voice_name": "\u7cfb\u7edf\u64ad\u97f3",
            "description": ["\u5e73\u7a33", "\u8bb2\u89e3"],
            "created_time": "2026-09-11T00:00:00Z",
            "emotion": "\u5e73\u7a33",
            "style": "\u8bb2\u89e3"
          }],
          "voice_cloning": [{
            "voice_id": "cloned-voice",
            "voice_name": "\u6211\u7684\u514b\u9686",
            "description": ["\u8d26\u53f7\u63d0\u4f9b"],
            "created_time": "2026-09-10T00:00:00Z"
          }],
          "voice_generation": [{
            "voice_id": "generated-voice",
            "voice_name": "\u6211\u7684\u751f\u6210",
            "description": ["\u5b9e\u9a8c"],
            "created_time": null
          }],
          "base_resp": {"status_code": 0, "status_msg": "success"}
        }"#;

        let voices = parse_voice_catalog_response(200, body).expect("catalog");

        assert_eq!(voices.len(), 3);
        assert_eq!(voices[0].source_type, CatalogSourceType::System);
        assert_eq!(voices[0].voice_id, "system-voice");
        assert_eq!(voices[0].emotion_label.as_deref(), Some("平稳"));
        assert_eq!(voices[0].style_label.as_deref(), Some("讲解"));
        assert_eq!(voices[0].description, ["平稳", "讲解"]);
        assert_eq!(voices[1].source_type, CatalogSourceType::Cloned);
        assert_eq!(voices[1].voice_id, "cloned-voice");
        assert_eq!(voices[2].source_type, CatalogSourceType::Generated);
        assert_eq!(voices[2].created_time, None);
    }

    #[test]
    fn parser_uses_only_provider_metadata_and_never_voice_id_suffixes() {
        let body = br#"{
          "system_voice": [{
            "voice_id": "male_0004_a_yuansheng",
            "voice_name": "\u9ed8\u8ba4\u97f3\u8272",
            "description": ["\u4f9b\u5e94\u5546\u6807\u7b7e"]
          }],
          "base_resp": {"status_code": 0}
        }"#;

        let voices = parse_voice_catalog_response(200, body).expect("catalog");

        assert_eq!(voices[0].voice_id, "male_0004_a_yuansheng");
        assert_eq!(voices[0].emotion_label, None);
        assert_eq!(voices[0].style_label, None);
        assert_eq!(voices[0].description, ["供应商标签"]);
    }

    #[test]
    fn parser_maps_authentication_failure_without_echoing_a_secret() {
        let secret = "catalog-secret-not-for-output";
        let error = parse_voice_catalog_response(
            401,
            format!(r#"{{"message":"Bearer {secret}"}}"#).as_bytes(),
        )
        .expect_err("401");

        assert_eq!(error, ProviderError::AuthenticationFailed);
        let debug = format!("{error:?}");
        let display = error.to_string();
        assert!(!debug.contains(secret));
        assert!(!display.contains(secret));
    }

    #[test]
    fn malformed_json_and_provider_status_are_rejected() {
        assert_eq!(
            parse_voice_catalog_response(200, br#"not json"#),
            Err(ProviderError::InvalidResponse)
        );
        assert_eq!(
            parse_voice_catalog_response(200, br#"{"base_resp":{"status_code":0}}"#)
                .expect("an empty successful catalog is valid"),
            Vec::<CatalogVoice>::new()
        );
        assert_eq!(
            parse_voice_catalog_response(
                200,
                br#"{"system_voice":[{"voice_id":"x"}],"base_resp":{"status_code":9}}"#
            ),
            Err(ProviderError::ProviderFailed)
        );
        assert_eq!(
            parse_voice_catalog_response(
                200,
                br#"{"system_voice":[{"voice_id":""}],"base_resp":{"status_code":0}}"#
            ),
            Err(ProviderError::InvalidResponse)
        );
    }

    fn client_debug_contains_configuration_names_but_not_credentials() {
        let client =
            SenseAudioClient::new("http://127.0.0.1:1", "SENSEAUDIO_API_KEY").expect("client");
        let debug = format!("{client:?}");
        assert!(debug.contains("127.0.0.1"));
        assert!(debug.contains("SENSEAUDIO_API_KEY"));
        assert!(!debug.contains("Bearer"));
    }

    fn synthesis_response(audio_hex: &str) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "data": {"audio": audio_hex, "status": 2},
            "extra_info": {
                "audio_length": 108,
                "audio_sample_rate": 32000,
                "audio_size": audio_hex.len() / 2,
                "bitrate": 128000,
                "audio_format": "mp3",
                "audio_channel": 2,
                "word_count": 4,
                "usage_characters": 8
            },
            "trace_id": "trace-1",
            "base_resp": {"status_code": 0, "status_msg": "success"}
        }))
        .expect("response JSON")
    }

    #[test]
    fn synthesis_parser_keeps_audio_trace_and_usage() {
        let body = synthesis_response("49443304");

        let response = parse_synthesis_response(200, &body, None).expect("synthesis");

        assert_eq!(response.audio_bytes, vec![0x49, 0x44, 0x33, 0x04]);
        assert_eq!(response.trace_id.as_deref(), Some("trace-1"));
        assert_eq!(response.usage_characters, Some(8));
        assert_eq!(response.audio_sample_rate, Some(32000));
        assert_eq!(response.audio_channel, Some(2));
        assert_eq!(response.audio_bitrate, Some(128000));
        assert_eq!(response.audio_length, Some(108));
    }

    /// 负向控制：provider 成功响应里的坏 hex 绝不能变成音频产物。
    #[test]
    fn synthesis_parser_rejects_missing_and_malformed_audio_payloads() {
        let empty = serde_json::to_vec(&serde_json::json!({
            "data": {"audio": "", "status": 2},
            "base_resp": {"status_code": 0}
        }))
        .expect("empty audio JSON");
        assert_eq!(
            parse_synthesis_response(200, &empty, None),
            Err(ProviderError::InvalidAudio)
        );

        for payload in ["4944330", "zz443304", "not-hex"] {
            let body = synthesis_response(payload);
            assert_eq!(
                parse_synthesis_response(200, &body, None),
                Err(ProviderError::InvalidAudio),
                "{payload} must not be accepted as audio"
            );
        }

        let failed_status = serde_json::to_vec(&serde_json::json!({
            "base_resp": {"status_code": 1001, "status_msg": "failed"}
        }))
        .expect("failed status JSON");
        assert_eq!(
            parse_synthesis_response(200, &failed_status, None),
            Err(ProviderError::ProviderFailed)
        );

        assert_eq!(
            parse_synthesis_response(200, b"not json", None),
            Err(ProviderError::InvalidResponse)
        );
    }

    #[test]
    fn synthesis_failures_map_to_stable_codes_without_retry_semantics() {
        assert_eq!(
            ProviderError::MissingApiKey.machine_code(),
            "SPEECH_AUTH_FAILED"
        );
        assert_eq!(
            ProviderError::AuthenticationFailed.machine_code(),
            "SPEECH_AUTH_FAILED"
        );
        assert_eq!(
            ProviderError::RateLimited.machine_code(),
            "SPEECH_RATE_LIMITED"
        );
        assert_eq!(
            ProviderError::ProviderFailed.machine_code(),
            "SPEECH_PROVIDER_FAILED"
        );
        assert_eq!(
            ProviderError::InvalidAudio.machine_code(),
            "SPEECH_AUDIO_INVALID"
        );

        // transport 失败是「不确定」：调用方必须返回 SPEECH_RESULT_UNKNOWN 而不是自动重放。
        assert!(ProviderError::Transport.is_unknown());
        assert!(!ProviderError::ProviderFailed.is_unknown());
        assert!(ProviderError::InvalidAudio.is_artifact_missing());
        assert!(!ProviderError::InvalidAudio.is_unknown());
    }

    #[test]
    fn synthesis_parser_never_echoes_the_api_key() {
        let secret = "synthesis-secret-not-for-output";
        let body = synthesis_response("49443304");
        let mut leaked = body.clone();
        leaked.extend_from_slice(secret.as_bytes());

        let error = parse_synthesis_response(200, &leaked, Some(secret)).expect_err("leak");

        assert_eq!(error, ProviderError::InvalidResponse);
        assert!(!format!("{error:?}").contains(secret));
    }
}
