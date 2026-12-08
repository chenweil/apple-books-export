//! Fish Audio 渠道的 CLI 合同测试。
//!
//! Fish Audio 是第三个渠道，也是第一个与另外两家**响应形状不同**的：目录是 `GET /model`，
//! 模型名走 HTTP 头 `model:`，成功响应是原始音频字节而不是 JSON+hex。这些差异如果只躺在
//! adapter 里，任何一处写错都只会在真实账号上表现为「打不开的音频」或「莫名其妙的 401」。
//! 这条测试把它们钉在 CLI 边界上：
//!
//! - 目录 = 自己的音色（`self=true`）+ 公共音色库第一页，训练中/下架/非 TTS 模型被过滤；
//! - `profile set` 落到 Fish Audio 时保存 `FISH_API_KEY`、`s3-pro-free` 与**单声道**音频规格；
//! - 该渠道没有 pitch，非 0 声调在**联网之前**就被拒；
//! - 合成请求带 `model` 头、`reference_id`、`prosody.{speed,volume}`，且不含任何 pitch；
//! - 二进制 MP3 被原样接受并通过本地帧头校验（单声道 32kHz/128kbps）；
//! - 402（没有额度）映射成 `SPEECH_QUOTA_EXHAUSTED`，而不是「结果不确定」；
//! - 密钥永远不进入输出或 Speech 状态文件。
//!
//! mock 是 `tests/fixtures/fishaudio_mock.py`：它按 Fish Audio 的真实形状校验请求，
//! 请求形状对不上就是 HTTP 400，而不是被测试放过。

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration as StdDuration;
use tempfile::TempDir;

/// mock 使用的测试密钥；断言它永不进入输出或落盘。
const TEST_KEY: &str = "fish-test-key";
/// 默认模型：免费档，未充值的账号也能真的跑通一次。
const FISH_MODEL: &str = "s3-pro-free";
/// 文档里的公开音色，同时也是本渠道的默认音色。
const DEFAULT_VOICE_ID: &str = "9a9cf47702da476aa4629e2506d4a857";
/// 一个普通的自有克隆音色。
const OWN_VOICE_ID: &str = "fish-own-voice-b";
/// 公共音色库里的音色。
const PUBLIC_VOICE_ID: &str = "fish-public-voice-1";
/// Annotation fixture 的高亮原文。
const HIGHLIGHT_TEXT: &str = "高亮正文";

fn mock_script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fishaudio_mock.py")
}

/// 构造一段真实可解析的**单声道** MP3：MPEG1 Layer III、32000Hz、128kbps、单声道。
///
/// 单声道是这个渠道的重点：立体声的 fixture 会让 `validate_audio` 的声道校验永远
/// 通过不了（或者更糟，通过了一个错误的规格）。
fn mono_mp3(frames: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    for _ in 0..frames {
        // 0xFB: MPEG1/Layer III/无 CRC；0x98: 128kbps/32000Hz；
        // 0xCC: 单声道、original=1。
        bytes.extend_from_slice(&[0xFF, 0xFB, 0x98, 0xCC]);
        let frame_length = 144 * 128_000 / 32_000;
        bytes.extend(std::iter::repeat(0u8).take(frame_length - 4));
    }
    bytes
}

struct PythonMockProvider {
    child: Child,
    base_url: String,
    summary_path: PathBuf,
    _work: TempDir,
}

impl PythonMockProvider {
    fn start(extra_args: &[&str]) -> Self {
        let work = tempfile::tempdir().expect("mock work dir");
        let port_file = work.path().join("port");
        let summary_path = work.path().join("requests.json");
        let audio_path = work.path().join("mono.mp3");
        fs::write(&audio_path, mono_mp3(4)).expect("mock audio file");

        let child = Command::new("python3")
            .arg(mock_script())
            .arg("--port-file")
            .arg(&port_file)
            .arg("--summary-file")
            .arg(&summary_path)
            .arg("--audio-file")
            .arg(&audio_path)
            .arg("--expected-key")
            .arg(TEST_KEY)
            .args(extra_args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn mock provider (python3 must be on PATH)");

        let port = wait_for_port(&port_file);
        Self {
            child,
            base_url: format!("http://127.0.0.1:{port}"),
            summary_path,
            _work: work,
        }
    }

    fn summary(&self) -> Value {
        serde_json::from_str(&fs::read_to_string(&self.summary_path).expect("mock request summary"))
            .expect("summary is JSON")
    }

    fn catalog_requests(&self) -> Vec<Value> {
        self.summary()["catalog_requests"]
            .as_array()
            .cloned()
            .expect("catalog_requests array")
    }

    fn voice_lookup_requests(&self) -> Vec<Value> {
        self.summary()["voice_lookup_requests"]
            .as_array()
            .cloned()
            .expect("voice_lookup_requests array")
    }

    fn tts_requests(&self) -> Vec<Value> {
        self.summary()["tts_requests"]
            .as_array()
            .cloned()
            .expect("tts_requests array")
    }

    /// mock 是否一个请求都没收到。
    ///
    /// summary 只在第一次请求时写盘，所以「没有请求」表现为文件不存在，
    /// 而不是两个空数组。
    fn received_no_requests(&self) -> bool {
        match fs::read_to_string(&self.summary_path) {
            Ok(text) => {
                let summary: Value = serde_json::from_str(&text).expect("summary is JSON");
                summary["catalog_requests"]
                    .as_array()
                    .map_or(true, |requests| requests.is_empty())
                    && summary["tts_requests"]
                        .as_array()
                        .map_or(true, |requests| requests.is_empty())
            }
            Err(_) => true,
        }
    }
}

impl Drop for PythonMockProvider {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn wait_for_port(port_file: &Path) -> String {
    for _ in 0..100 {
        if let Ok(text) = fs::read_to_string(port_file) {
            if !text.trim().is_empty() {
                return text.trim().to_string();
            }
        }
        std::thread::sleep(StdDuration::from_millis(50));
    }
    panic!("mock provider did not write its port file");
}

/// Apple Books fixture + 隔离 HOME 的 Speech 状态根。
struct Fixture {
    home: TempDir,
}

impl Fixture {
    fn new() -> Self {
        let home = tempfile::tempdir().expect("fixture home");
        let annotation_dir = home
            .path()
            .join("Library/Containers/com.apple.iBooksX/Data/Documents/AEAnnotation");
        let library_dir = home
            .path()
            .join("Library/Containers/com.apple.iBooksX/Data/Documents/BKLibrary");
        fs::create_dir_all(&annotation_dir).expect("annotation directory");
        fs::create_dir_all(&library_dir).expect("library directory");

        let annotation_conn = rusqlite::Connection::open(annotation_dir.join("annotations.sqlite"))
            .expect("annotation database");
        annotation_conn
            .execute_batch(
                "CREATE TABLE ZAEANNOTATION (
                    Z_PK INTEGER PRIMARY KEY,
                    ZANNOTATIONASSETID TEXT,
                    ZANNOTATIONSELECTEDTEXT TEXT,
                    ZANNOTATIONNOTE TEXT,
                    ZANNOTATIONLOCATION TEXT,
                    ZANNOTATIONCREATIONDATE REAL,
                    ZANNOTATIONTYPE INTEGER,
                    ZANNOTATIONDELETED INTEGER
                );",
            )
            .expect("annotation schema");
        annotation_conn
            .execute(
                "INSERT INTO ZAEANNOTATION VALUES (41, 'book-1', ?1, NULL, 'epubcfi(/6/2)', 0.0, 3, 0)",
                rusqlite::params![HIGHLIGHT_TEXT],
            )
            .expect("highlight-only annotation");

        let library_conn = rusqlite::Connection::open(library_dir.join("library.sqlite"))
            .expect("library database");
        library_conn
            .execute_batch(
                "CREATE TABLE ZBKLIBRARYASSET (
                    Z_PK INTEGER PRIMARY KEY,
                    ZASSETID TEXT,
                    ZTITLE TEXT,
                    ZAUTHOR TEXT,
                    ZSORTKEY TEXT
                );",
            )
            .expect("library schema");
        library_conn
            .execute(
                "INSERT OR IGNORE INTO ZBKLIBRARYASSET VALUES (1, 'book-1', '测试书', '测试作者', 'book-1')",
                rusqlite::params![],
            )
            .expect("library row");

        Self { home }
    }

    /// 移除全部代理变量与三家的凭证：请求只能直达本地 mock。
    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_apple-books-exporter"));
        command
            .env("HOME", self.home.path())
            .env_remove("SENSEAUDIO_API_KEY")
            .env_remove("SENSEAUDIO_API_BASE_URL")
            .env_remove("MINIMAX_API_KEY")
            .env_remove("MINIMAX_SUBSCRIPTION_KEY")
            .env_remove("MINIMAX_API_BASE_URL")
            .env_remove("FISH_API_KEY")
            .env_remove("FISH_API_BASE_URL")
            .env_remove("HTTP_PROXY")
            .env_remove("http_proxy")
            .env_remove("HTTPS_PROXY")
            .env_remove("https_proxy")
            .env_remove("ALL_PROXY")
            .env_remove("all_proxy")
            .env_remove("NO_PROXY")
            .env_remove("no_proxy");
        command
    }

    fn run_with(&self, args: &[&str], provider: &PythonMockProvider, key: Option<&str>) -> Output {
        let mut command = self.command();
        command
            .args(args)
            .env("FISH_API_BASE_URL", &provider.base_url);
        if let Some(key) = key {
            command.env("FISH_API_KEY", key);
        }
        command.output().expect("run CLI")
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().expect("run CLI")
    }

    fn speech_root(&self) -> PathBuf {
        self.home
            .path()
            .join("Library/Application Support/books-exporter/speech")
    }

    fn config_path(&self) -> PathBuf {
        self.speech_root().join("config.json")
    }

    fn config(&self) -> Value {
        let text = fs::read_to_string(self.config_path()).expect("config.json exists");
        serde_json::from_str(&text).expect("config.json is JSON")
    }

    fn speech_root_files(&self) -> Vec<(PathBuf, Vec<u8>)> {
        fn walk(dir: &Path, files: &mut Vec<(PathBuf, Vec<u8>)>) {
            let entries = match fs::read_dir(dir) {
                Ok(entries) => entries,
                Err(_) => return,
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, files);
                } else {
                    let bytes = fs::read(&path).expect("read speech state file");
                    files.push((path, bytes));
                }
            }
        }
        let mut files = Vec::new();
        walk(&self.speech_root(), &mut files);
        files
    }
}

fn succeeded(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "expected success, stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stderr.is_empty(),
        "success must keep stderr empty, got: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("stdout is a single JSON document")
}

fn failed(output: &Output) -> Value {
    assert!(!output.status.success(), "expected failure");
    assert!(
        output.stdout.is_empty(),
        "failure must keep stdout empty, got: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    serde_json::from_slice(&output.stderr).expect("stderr is a single JSON error document")
}

fn switch_to_fishaudio(fixture: &Fixture) -> Value {
    let value = succeeded(&fixture.run(&[
        "speech",
        "profile",
        "set",
        "--provider",
        "fishaudio",
        "--voice-id",
        DEFAULT_VOICE_ID,
        "--json",
    ]));
    value["receipt"].clone()
}

#[test]
fn the_catalog_combines_own_voices_with_the_public_library() {
    let fixture = Fixture::new();
    let provider = PythonMockProvider::start(&[]);

    let value = succeeded(&fixture.run_with(
        &["speech", "voices", "--provider", "fishaudio", "--json"],
        &provider,
        Some(TEST_KEY),
    ));

    assert_eq!(value["receipt"]["provider"], "fishaudio");
    let voices = value["receipt"]["voices"]
        .as_array()
        .expect("voices array")
        .clone();
    let ids: Vec<&str> = voices
        .iter()
        .filter_map(|voice| voice["voice_id"].as_str())
        .collect();

    assert!(
        ids.contains(&DEFAULT_VOICE_ID),
        "own voice missing: {ids:?}"
    );
    assert!(ids.contains(&OWN_VOICE_ID), "own voice missing: {ids:?}");
    assert!(
        ids.contains(&PUBLIC_VOICE_ID),
        "a new account has no own voices; the public library page must be included: {ids:?}"
    );
    assert!(
        !ids.contains(&"fish-training-voice"),
        "a model that is still training cannot synthesize: {ids:?}"
    );

    // 两段来源必须被如实标注：自己的模型是克隆音色，公共音色库是供应商提供的音色。
    let own = voices
        .iter()
        .find(|voice| voice["voice_id"] == DEFAULT_VOICE_ID)
        .expect("own voice");
    assert_eq!(own["source_type"], "cloned");
    let public = voices
        .iter()
        .find(|voice| voice["voice_id"] == PUBLIC_VOICE_ID)
        .expect("public voice");
    assert_eq!(public["source_type"], "system");

    // 目录请求是 GET /model：一次 self=true，一次公共库。
    let requests = provider.catalog_requests();
    assert_eq!(requests.len(), 2, "got {requests:?}");
    assert_eq!(requests[0]["self"], true);
    assert_eq!(requests[1]["self"], false);
    assert_eq!(requests[0]["page_size"], "100");
    assert!(requests
        .iter()
        .all(|request| request["authorization_valid"] == true));
}

#[test]
fn selecting_fishaudio_persists_its_model_key_env_and_mono_audio_spec() {
    let fixture = Fixture::new();

    let receipt = switch_to_fishaudio(&fixture);

    assert_eq!(receipt["profile"]["provider"], "fishaudio");
    assert_eq!(
        receipt["profile"]["model"], FISH_MODEL,
        "the free tier must be the default: an account without credit can still generate"
    );
    assert_eq!(receipt["profile"]["voice_id"], DEFAULT_VOICE_ID);
    assert_eq!(receipt["api_key_env"], "FISH_API_KEY");
    assert_eq!(receipt["credential"], "api_points");
    assert_eq!(
        receipt["profile"]["audio"]["channel"], 1,
        "Fish Audio only returns mono MP3; a stereo profile would fail local validation \
         on every generation after the provider already billed it"
    );
    assert_eq!(receipt["profile"]["audio"]["sample_rate"], 32000);
    assert_eq!(receipt["profile"]["audio"]["bitrate"], 128000);

    let config = fixture.config();
    assert_eq!(config["voice_profile"]["provider"], "fishaudio");
    assert_eq!(config["api_key_env"], "FISH_API_KEY");
    assert_eq!(config["voice_profile"]["audio"]["channel"], 1);
}

#[test]
fn a_channel_without_pitch_refuses_a_non_zero_pitch_before_any_network_call() {
    let fixture = Fixture::new();
    let provider = PythonMockProvider::start(&[]);

    let rejected = failed(&fixture.run_with(
        &[
            "speech",
            "profile",
            "set",
            "--provider",
            "fishaudio",
            "--voice-id",
            DEFAULT_VOICE_ID,
            "--pitch",
            "3",
            "--json",
        ],
        &provider,
        Some(TEST_KEY),
    ));

    assert_eq!(rejected["error"]["code"], "SPEECH_PROFILE_INVALID");
    assert_eq!(rejected["error"]["details"]["field"], "pitch");
    assert_eq!(
        rejected["error"]["details"]["reason"], "unsupported_parameter",
        "the profile must not claim a parameter this channel cannot honour"
    );
    assert!(
        provider.received_no_requests(),
        "the refusal must happen before any network call"
    );
    assert!(
        !fixture.config_path().exists(),
        "a rejected profile must not be written"
    );
}

#[test]
fn generating_through_fishaudio_sends_the_documented_shape_and_accepts_binary_audio() {
    let fixture = Fixture::new();
    let provider = PythonMockProvider::start(&[]);
    switch_to_fishaudio(&fixture);

    let receipt = succeeded(&fixture.run_with(
        &[
            "speech",
            "generate",
            "--asset-id",
            "book-1",
            "--annotation-id",
            "annotation-41",
            "--content",
            "highlight",
            "--json",
        ],
        &provider,
        Some(TEST_KEY),
    ));

    let generate = &receipt["receipt"];
    assert_eq!(generate["profile"]["provider"], "fishaudio");
    assert_eq!(generate["source"], "provider");
    // 二进制响应被原样接受，并且通过本地单声道帧头校验。
    assert_eq!(generate["audio"]["channel"], 1, "{generate:?}");
    assert_eq!(generate["audio"]["sample_rate"], 32000);

    let requests = provider.tts_requests();
    assert_eq!(requests.len(), 1, "got {requests:?}");
    let request = &requests[0];
    assert_eq!(
        request["model_header"], FISH_MODEL,
        "Fish Audio takes the model in a header, not in the body"
    );
    assert_eq!(request["reference_id"], DEFAULT_VOICE_ID);
    assert_eq!(request["format"], "mp3");
    assert_eq!(request["sample_rate"], 32000);
    assert_eq!(request["mp3_bitrate"], 128);
    assert_eq!(request["normalize"], true);
    assert_eq!(request["speed"], 1.0);
    assert_eq!(
        request["volume"], 0.0,
        "volume is in decibels here: 1.00x is 0 dB, not 1.0"
    );
    assert_eq!(request["has_pitch"], false, "this channel has no pitch");
    assert_eq!(
        request["prosody_keys"],
        serde_json::json!(["speed", "volume"]),
        "no extra prosody fields"
    );
    assert_eq!(
        request["text_sha256"],
        serde_json::json!(sha256_hex(HIGHLIGHT_TEXT))
    );
}

#[test]
fn a_missing_credit_is_a_definitive_quota_failure() {
    let fixture = Fixture::new();
    let provider = PythonMockProvider::start(&["--tts-status", "402"]);
    switch_to_fishaudio(&fixture);

    let rejected = failed(&fixture.run_with(
        &[
            "speech",
            "generate",
            "--asset-id",
            "book-1",
            "--annotation-id",
            "annotation-41",
            "--content",
            "highlight",
            "--json",
        ],
        &provider,
        Some(TEST_KEY),
    ));

    assert_eq!(
        rejected["error"]["code"], "SPEECH_QUOTA_EXHAUSTED",
        "402 means no credit: the request was refused, the synthesis never started"
    );
    assert_eq!(rejected["error"]["details"]["reason"], "quota_exhausted");
    assert_eq!(
        rejected["error"]["details"]["outcome"], "failed",
        "a refused request is a definitive failure, not an unknown result"
    );
}

#[test]
fn an_unauthorized_request_is_a_stable_authentication_failure() {
    let fixture = Fixture::new();
    let provider = PythonMockProvider::start(&[]);

    let rejected = failed(&fixture.run_with(
        &["speech", "voices", "--provider", "fishaudio", "--json"],
        &provider,
        Some("wrong-key"),
    ));

    assert_eq!(rejected["error"]["code"], "SPEECH_AUTH_FAILED");
    assert_eq!(
        rejected["error"]["details"]["reason"],
        "authentication_failed"
    );
    let text = rejected.to_string();
    assert!(
        !text.contains("wrong-key") && !text.contains(TEST_KEY),
        "the key must never be echoed: {text}"
    );
}

#[test]
fn a_credential_kind_is_rejected_where_the_channel_has_only_one_wallet() {
    let fixture = Fixture::new();

    let rejected = failed(&fixture.run(&[
        "speech",
        "voices",
        "--provider",
        "fishaudio",
        "--credential",
        "subscription",
        "--json",
    ]));

    assert_eq!(rejected["error"]["code"], "SPEECH_PROFILE_INVALID");
    assert_eq!(rejected["error"]["details"]["field"], "credential");
    assert_eq!(
        rejected["error"]["details"]["reason"],
        "unsupported_credential"
    );
}

#[test]
fn no_fishaudio_secret_reaches_the_speech_state_root_or_the_output() {
    let fixture = Fixture::new();
    let provider = PythonMockProvider::start(&[]);
    switch_to_fishaudio(&fixture);

    let output = fixture.run_with(
        &[
            "speech",
            "generate",
            "--asset-id",
            "book-1",
            "--annotation-id",
            "annotation-41",
            "--content",
            "highlight",
            "--json",
        ],
        &provider,
        Some(TEST_KEY),
    );
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !combined.contains(TEST_KEY),
        "the API key must never reach the command output"
    );

    for (path, bytes) in fixture.speech_root_files() {
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !text.contains(TEST_KEY),
            "speech state file {} persisted the API key",
            path.display()
        );
    }
}

fn sha256_hex(text: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    format!("{:x}", hasher.finalize())
}

// MARK: - 自定义音色（ID + 名字由用户维护）

/// 公共音色库里存在、但不在目录第一页的 ID：这正是需要手填的场景。
const EXTRA_PUBLIC_VOICE_ID: &str = "fish-library-extra";

#[test]
fn a_custom_voice_can_be_added_by_id_and_survives_a_refresh() {
    let fixture = Fixture::new();
    let provider = PythonMockProvider::start(&[]);
    // 先浏览一次目录，让本地有一份「供应商返回了什么」的缓存。
    succeeded(&fixture.run_with(
        &["speech", "voices", "--provider", "fishaudio", "--json"],
        &provider,
        Some(TEST_KEY),
    ));

    let added = succeeded(&fixture.run_with(
        &[
            "speech",
            "voice",
            "add",
            EXTRA_PUBLIC_VOICE_ID,
            "--name",
            "我的旁白",
            "--provider",
            "fishaudio",
            "--json",
        ],
        &provider,
        Some(TEST_KEY),
    ));

    assert_eq!(added["receipt"]["operation"], "voice_add");
    assert_eq!(added["receipt"]["provider"], "fishaudio");
    let saved = added["receipt"]["voices"]
        .as_array()
        .expect("voices array")
        .clone();
    let entry = saved
        .iter()
        .find(|voice| voice["voice_id"] == EXTRA_PUBLIC_VOICE_ID)
        .expect("the added voice must be in the list");
    assert_eq!(
        entry["voice_name"], "我的旁白",
        "the user's own label wins over the provider's title"
    );

    // 加入前先核实了 ID：请求打到单条查询端点，而不是凭空相信一个字符串。
    let lookups = provider.voice_lookup_requests();
    assert_eq!(lookups.len(), 1, "got {lookups:?}");
    assert_eq!(lookups[0]["voice_id"], EXTRA_PUBLIC_VOICE_ID);
    assert_eq!(lookups[0]["http_status"], 200);

    // 刷新目录会整个替换缓存；自定义条目不能因此消失。
    let refreshed = succeeded(&fixture.run_with(
        &[
            "speech",
            "voices",
            "--provider",
            "fishaudio",
            "--refresh",
            "--json",
        ],
        &provider,
        Some(TEST_KEY),
    ));
    let voices = refreshed["receipt"]["voices"]
        .as_array()
        .expect("voices array")
        .clone();
    let entry = voices
        .iter()
        .find(|voice| voice["voice_id"] == EXTRA_PUBLIC_VOICE_ID)
        .expect("a refresh must not drop a user-added voice");
    assert_eq!(entry["source_type"], "custom");
    assert_eq!(entry["voice_name"], "我的旁白");

    let listed = succeeded(&fixture.run(&[
        "speech",
        "voice",
        "list",
        "--provider",
        "fishaudio",
        "--json",
    ]));
    assert_eq!(listed["receipt"]["operation"], "voice_list");
    assert_eq!(
        listed["receipt"]["voices"].as_array().map(Vec::len),
        Some(1)
    );
}

#[test]
fn an_unknown_or_unusable_voice_id_is_never_saved() {
    let fixture = Fixture::new();
    let provider = PythonMockProvider::start(&[]);

    for (voice_id, why) in [
        ("no-such-voice", "供应商根本没有这个 ID"),
        ("fish-lookup-training", "存在但还在训练，合成不了"),
    ] {
        let rejected = failed(&fixture.run_with(
            &[
                "speech",
                "voice",
                "add",
                voice_id,
                "--provider",
                "fishaudio",
                "--json",
            ],
            &provider,
            Some(TEST_KEY),
        ));
        assert_eq!(
            rejected["error"]["code"], "SPEECH_VOICE_UNAVAILABLE",
            "{why}"
        );
        assert_eq!(rejected["error"]["details"]["reason"], "voice_unavailable");

        let listed = succeeded(&fixture.run(&[
            "speech",
            "voice",
            "list",
            "--provider",
            "fishaudio",
            "--json",
        ]));
        assert_eq!(
            listed["receipt"]["voices"].as_array().map(Vec::len),
            Some(0),
            "a rejected id must not be persisted: {why}"
        );
    }
}

#[test]
fn removing_a_custom_voice_takes_it_out_of_the_catalog() {
    let fixture = Fixture::new();
    let provider = PythonMockProvider::start(&[]);

    succeeded(&fixture.run_with(
        &[
            "speech",
            "voice",
            "add",
            EXTRA_PUBLIC_VOICE_ID,
            "--provider",
            "fishaudio",
            "--json",
        ],
        &provider,
        Some(TEST_KEY),
    ));
    // 不加 --name：名字来自供应商返回的标题。
    let listed = succeeded(&fixture.run(&[
        "speech",
        "voice",
        "list",
        "--provider",
        "fishaudio",
        "--json",
    ]));
    assert_eq!(
        listed["receipt"]["voices"][0]["voice_name"],
        "Library Extra Voice"
    );

    let removed = succeeded(&fixture.run(&[
        "speech",
        "voice",
        "remove",
        EXTRA_PUBLIC_VOICE_ID,
        "--provider",
        "fishaudio",
        "--json",
    ]));
    assert_eq!(removed["receipt"]["operation"], "voice_remove");
    assert_eq!(
        removed["receipt"]["voices"].as_array().map(Vec::len),
        Some(0)
    );

    let voices = succeeded(&fixture.run_with(
        &[
            "speech",
            "voices",
            "--provider",
            "fishaudio",
            "--refresh",
            "--json",
        ],
        &provider,
        Some(TEST_KEY),
    ));
    assert!(
        !voices["receipt"]["voices"]
            .as_array()
            .expect("voices")
            .iter()
            .any(|voice| voice["voice_id"] == EXTRA_PUBLIC_VOICE_ID),
        "a removed custom voice must not come back with the catalog"
    );
}

#[test]
fn a_channel_that_cannot_look_up_one_voice_refuses_to_add_one() {
    let fixture = Fixture::new();
    let provider = PythonMockProvider::start(&[]);

    let rejected = failed(&fixture.run_with(
        &[
            "speech",
            "voice",
            "add",
            "male_0004_a",
            "--provider",
            "senseaudio",
            "--json",
        ],
        &provider,
        Some(TEST_KEY),
    ));

    assert_eq!(rejected["error"]["code"], "SPEECH_VOICE_IMPORT_UNSUPPORTED");
    assert_eq!(
        rejected["error"]["details"]["reason"],
        "voice_import_unsupported"
    );
    assert!(
        provider.received_no_requests(),
        "an unsupported channel must be refused before any network call"
    );
}

#[test]
fn generating_with_a_custom_voice_passes_catalog_verification() {
    let fixture = Fixture::new();
    let provider = PythonMockProvider::start(&[]);

    // 加一个不在目录第一页、也不是默认音色的 ID，再把 profile 指过去。
    succeeded(&fixture.run_with(
        &[
            "speech",
            "voice",
            "add",
            EXTRA_PUBLIC_VOICE_ID,
            "--name",
            "自定义旁白",
            "--provider",
            "fishaudio",
            "--json",
        ],
        &provider,
        Some(TEST_KEY),
    ));
    succeeded(&fixture.run(&[
        "speech",
        "profile",
        "set",
        "--provider",
        "fishaudio",
        "--voice-id",
        EXTRA_PUBLIC_VOICE_ID,
        "--json",
    ]));

    let receipt = succeeded(&fixture.run_with(
        &[
            "speech",
            "generate",
            "--asset-id",
            "book-1",
            "--annotation-id",
            "annotation-41",
            "--content",
            "highlight",
            "--json",
        ],
        &provider,
        Some(TEST_KEY),
    ));
    assert_eq!(receipt["receipt"]["source"], "provider");

    let requests = provider.tts_requests();
    assert_eq!(
        requests.len(),
        1,
        "a voice the user added by id must be usable for real synthesis: {requests:?}"
    );
    assert_eq!(requests[0]["reference_id"], EXTRA_PUBLIC_VOICE_ID);
}

#[test]
fn a_custom_name_wins_over_the_providers_title_for_the_same_id() {
    let fixture = Fixture::new();
    let provider = PythonMockProvider::start(&[]);

    // 这个 ID 本来就在目录第一页里。用户还是加了一次，并给了自己的名字：两个命令
    // 必须显示同一个名字，否则下拉框里叫什么取决于谁先被读到。
    succeeded(&fixture.run_with(
        &[
            "speech",
            "voice",
            "add",
            PUBLIC_VOICE_ID,
            "--name",
            "我认得出的名字",
            "--provider",
            "fishaudio",
            "--json",
        ],
        &provider,
        Some(TEST_KEY),
    ));

    let catalog = succeeded(&fixture.run_with(
        &["speech", "voices", "--provider", "fishaudio", "--json"],
        &provider,
        Some(TEST_KEY),
    ));
    let entry = catalog["receipt"]["voices"]
        .as_array()
        .expect("voices")
        .iter()
        .find(|voice| voice["voice_id"] == PUBLIC_VOICE_ID)
        .expect("the voice must still be listed")
        .clone();
    assert_eq!(entry["voice_name"], "我认得出的名字");
    assert_eq!(entry["source_type"], "custom");
}
