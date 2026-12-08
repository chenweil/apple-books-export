//! MiniMax 渠道的 CLI 合同测试。
//!
//! SenseAudio 是首个供应商，MiniMax 是第二个渠道。这条测试把「渠道选择」这件事在
//! **CLI 边界上**钉死，避免第二家供应商只是躺在 adapter 里、却没有任何一条命令能真正
//! 走到它：
//!
//! - `speech profile set` 能落到 MiniMax，且凭证种类决定读哪个环境变量；
//! - 不支持的凭证种类在**联网和落盘之前**就被拒（SenseAudio 只有一个 Bearer 凭证，
//!   静默接受 `--credential subscription` 会让用户以为配额切了，实际毫无作用）；
//! - 未知 provider 被拒，且不留下配置；
//! - `speech voices --provider minimax` 是**只读预览**：不写配置、不写 Voice Profile，
//!   但确实按 MiniMax 的契约请求了目录；
//! - MiniMax 的 `t2a_v2` 请求体不含 `emotion`/`style`；
//! - `base_resp.status_code = 2056`（M Plan 资源用尽）必须映射成稳定的
//!   `SPEECH_QUOTA_EXHAUSTED`，而不是笼统的 `SPEECH_RESULT_UNKNOWN`；
//! - 任何 Speech 状态文件都不出现密钥明文。
//!
//! mock 走的是 `tests/fixtures/senseaudio_mock.py --provider minimax`：它按 MiniMax 的
//! 真实契约（模型 `speech-2.8-hd`、真实音色 ID 命名空间）校验请求，因此「请求形状对不上」
//! 会变成 HTTP 400 而不是被测试放过。

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration as StdDuration;
use tempfile::TempDir;

/// mock provider 使用的测试密钥；断言它永不进入输出或落盘。
const TEST_KEY: &str = "minimax-test-key";
/// 探测 secret 落盘的 canary 值。
const SECRET_CANARY: &str = "canary-secret-minimax-7c31-do-not-persist";
/// Annotation fixture 的高亮原文；同时用作「原文不得进入 JSON」的探测串。
const HIGHLIGHT_TEXT: &str = "高亮正文";
/// MiniMax 默认模型名。
const MINIMAX_MODEL: &str = "speech-2.8-hd";
/// MiniMax 的真实音色 ID 命名空间，与 SenseAudio 的 `male_0004_a` 完全不同。
const MINIMAX_VOICE_ID: &str = "male-qn-qingse";
/// 另一个真实 MiniMax 音色；它的 ID 含空格与括号，用来证明 CLI 按精确 ID 匹配。
const MINIMAX_SPACED_VOICE_ID: &str = "Chinese (Mandarin)_Lyrical_Voice";

/// `tests/fixtures/senseaudio_mock.py` 的位置。
fn mock_script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/senseaudio_mock.py")
}

/// 进程内子进程 mock provider：按 `--provider` 选择契约，并可注入 `base_resp` 业务失败码。
struct PythonMockProvider {
    child: Child,
    base_url: String,
    summary_path: PathBuf,
    /// 保留 TempDir，让 mock 的 port/summary/audio 文件活到子进程退出。
    _work: TempDir,
}

impl PythonMockProvider {
    fn start(extra_args: &[&str]) -> Self {
        let work = tempfile::tempdir().expect("mock work dir");
        let port_file = work.path().join("port");
        let summary_path = work.path().join("requests.json");
        let audio_path = work.path().join("mock.mp3");

        // 一个可解析的最小 MP3：MPEG1 Layer III、128kbps、32000Hz、立体声。
        let mut audio = Vec::new();
        for _ in 0..2 {
            audio.extend_from_slice(&[0xFF, 0xFB, 0x98, 0x0C]);
            let length = 144 * 128_000 / 32_000;
            audio.extend(std::iter::repeat(0u8).take(length - 4));
        }
        fs::write(&audio_path, &audio).expect("mock audio file");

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

        // mock 写完 port 文件才代表可以接收连接；不靠 sleep 猜。
        let port = wait_for_port(&port_file);
        Self {
            child,
            base_url: format!("http://127.0.0.1:{port}"),
            summary_path,
            _work: work,
        }
    }

    /// mock 记录的合成请求摘要（只含形状与哈希，不含原文、Authorization 或音频 hex）。
    fn tts_requests(&self) -> Vec<Value> {
        self.summary()["tts_requests"]
            .as_array()
            .cloned()
            .expect("tts_requests array")
    }

    fn voice_requests(&self) -> Vec<Value> {
        self.summary()["voice_requests"]
            .as_array()
            .cloned()
            .expect("voice_requests array")
    }

    fn summary(&self) -> Value {
        serde_json::from_str(&fs::read_to_string(&self.summary_path).expect("mock request summary"))
            .expect("summary is JSON")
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
        std::fs::create_dir_all(&annotation_dir).expect("annotation directory");
        std::fs::create_dir_all(&library_dir).expect("library directory");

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
        annotation_conn
            .execute(
                "INSERT INTO ZAEANNOTATION VALUES (42, 'book-1', '第二段高亮', NULL, 'epubcfi(/6/3)', 0.0, 3, 0)",
                rusqlite::params![],
            )
            .expect("second highlight annotation");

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

    /// 移除全部代理变量与两家供应商的凭证：请求只能直达本地 mock。
    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_apple-books-exporter"));
        command
            .env("HOME", self.home.path())
            .env_remove("SENSEAUDIO_API_KEY")
            .env_remove("SENSEAUDIO_API_BASE_URL")
            .env_remove("MINIMAX_API_KEY")
            .env_remove("MINIMAX_SUBSCRIPTION_KEY")
            .env_remove("MINIMAX_API_BASE_URL")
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

    /// 指向 mock provider 的命令；base url 是显式注入，dead-proxy 变量已全部移除。
    fn run_with(&self, args: &[&str], provider: &PythonMockProvider, key: Option<&str>) -> Output {
        let mut command = self.command();
        command
            .args(args)
            .env("MINIMAX_API_BASE_URL", &provider.base_url);
        if let Some(key) = key {
            command.env("MINIMAX_API_KEY", key);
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

    /// 隔离 HOME 下 Speech 状态根的全部文件内容。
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

/// 断言一份错误信封带稳定错误码与可执行 remediation，且不泄漏密钥或原文。
fn assert_stable_error_envelope(error: &Value, context: &str) {
    assert_eq!(error["schema_version"], 1, "{context} must be versioned");
    let code = error["error"]["code"]
        .as_str()
        .unwrap_or_else(|| panic!("{context} must have a stable error code"));
    assert!(
        code.chars().all(|c| c.is_ascii_uppercase() || c == '_'),
        "{context} error code `{code}` is not SCREAMING_SNAKE_CASE"
    );
    let remediation = error["error"]["remediation"]
        .as_str()
        .unwrap_or_else(|| panic!("{context} error `{code}` must carry actionable remediation"));
    assert!(
        remediation.len() > 20,
        "{context} remediation is not actionable"
    );
    let text = serde_json::to_string(error).expect("serialize error envelope");
    for forbidden in [TEST_KEY, SECRET_CANARY, HIGHLIGHT_TEXT, "Bearer "] {
        assert!(
            !text.contains(forbidden),
            "{context} leaked `{forbidden}`: {text}"
        );
    }
}

/// 切到 MiniMax 并把配置读回来，返回 `speech profile show --json` 的回执。
fn switch_to_minimax(fixture: &Fixture) -> Value {
    let value = succeeded(&fixture.run(&[
        "speech",
        "profile",
        "set",
        "--provider",
        "minimax",
        "--voice-id",
        MINIMAX_VOICE_ID,
        "--json",
    ]));
    value["receipt"].clone()
}

#[test]
fn selecting_the_minimax_provider_persists_its_own_model_key_env_and_credential() {
    let fixture = Fixture::new();

    let receipt = switch_to_minimax(&fixture);

    assert_eq!(receipt["profile"]["provider"], "minimax");
    assert_eq!(
        receipt["profile"]["model"], MINIMAX_MODEL,
        "selecting a provider must carry that provider's model, never SenseAudio's"
    );
    assert_eq!(receipt["profile"]["voice_id"], MINIMAX_VOICE_ID);
    assert_eq!(
        receipt["api_key_env"], "MINIMAX_API_KEY",
        "the MiniMax profile must not keep reading SENSEAUDIO_API_KEY: that would \
         produce an unactionable 401"
    );
    assert_eq!(receipt["credential"], "api_points");

    let config = fixture.config();
    assert_eq!(config["voice_profile"]["provider"], "minimax");
    assert_eq!(config["voice_profile"]["model"], MINIMAX_MODEL);
    assert_eq!(config["api_key_env"], "MINIMAX_API_KEY");

    // 重新读一次必须给出同一份身份：切换是持久化状态，不是单次覆盖。
    let shown = succeeded(&fixture.run(&["speech", "profile", "show", "--json"]));
    assert_eq!(shown["receipt"]["profile"]["provider"], "minimax");
    assert_eq!(shown["receipt"]["api_key_env"], "MINIMAX_API_KEY");
    assert_eq!(shown["receipt"]["credential"], "api_points");
}

#[test]
fn choosing_a_voice_id_from_the_other_namespace_is_still_exact_matching() {
    let fixture = Fixture::new();

    // MiniMax 的 ID 含空格与括号，但 CLI 仍按精确 ID 匹配：带前导空格必须被拒，
    // 否则「拼错音色」会静默变成一个目录里不存在的 ID。
    let padded = failed(&fixture.run(&[
        "speech",
        "profile",
        "set",
        "--provider",
        "minimax",
        "--voice-id",
        " male-qn-qingse",
        "--json",
    ]));
    assert_eq!(padded["error"]["code"], "SPEECH_PROFILE_INVALID");
    assert_eq!(padded["error"]["details"]["field"], "voice_id");
    assert_eq!(padded["error"]["details"]["reason"], "invalid_format");

    let receipt = switch_to_minimax(&fixture);
    assert_eq!(receipt["profile"]["voice_id"], MINIMAX_VOICE_ID);

    // 含空格的合法 ID 原样保存，不被 trim 或改写。
    let spaced = succeeded(&fixture.run(&[
        "speech",
        "profile",
        "set",
        "--provider",
        "minimax",
        "--voice-id",
        MINIMAX_SPACED_VOICE_ID,
        "--json",
    ]));
    assert_eq!(
        spaced["receipt"]["profile"]["voice_id"], MINIMAX_SPACED_VOICE_ID,
        "a legitimate MiniMax voice id containing spaces must round-trip verbatim"
    );
}

#[test]
fn switching_the_credential_kind_moves_the_default_key_env_between_the_two_minimax_wallets() {
    let fixture = Fixture::new();
    switch_to_minimax(&fixture);

    let subscription = succeeded(&fixture.run(&[
        "speech",
        "profile",
        "set",
        "--provider",
        "minimax",
        "--voice-id",
        MINIMAX_VOICE_ID,
        "--credential",
        "subscription",
        "--json",
    ]));
    assert_eq!(subscription["receipt"]["credential"], "subscription");
    assert_eq!(
        subscription["receipt"]["api_key_env"], "MINIMAX_SUBSCRIPTION_KEY",
        "a subscription key lives in a different environment variable: leaving \
         MINIMAX_API_KEY in place would bill the wrong wallet"
    );

    // 切回按量计费必须同时把变量名切回按量的那一支：配置会报告 api_points，
    // 却仍然读着订阅 Key，回执就在说谎，费用也会记到另一个钱包上。
    let api_points = succeeded(&fixture.run(&[
        "speech",
        "profile",
        "set",
        "--provider",
        "minimax",
        "--voice-id",
        MINIMAX_VOICE_ID,
        "--credential",
        "api_points",
        "--json",
    ]));
    assert_eq!(
        api_points["receipt"]["credential"], "api_points",
        "switching back must be reported honestly in the receipt"
    );
    assert_eq!(
        api_points["receipt"]["api_key_env"], "MINIMAX_API_KEY",
        "switching the wallet back must also switch the key variable back; otherwise the \
         profile says api_points while still reading the subscription key"
    );
    assert_eq!(
        fixture.config()["credential"],
        serde_json::json!("api_points"),
        "the credential kind is persisted state and must survive a reload"
    );
}

#[test]
fn an_explicit_api_key_env_wins_over_the_automatic_per_credential_default() {
    let fixture = Fixture::new();

    // 显式给过的名字是用户的决定，自动切换不能覆盖它。
    let explicit = succeeded(&fixture.run(&[
        "speech",
        "profile",
        "set",
        "--provider",
        "minimax",
        "--voice-id",
        MINIMAX_VOICE_ID,
        "--api-key-env",
        "CUSTOM_MINIMAX_KEY",
        "--json",
    ]));
    assert_eq!(
        explicit["receipt"]["api_key_env"], "CUSTOM_MINIMAX_KEY",
        "an explicit --api-key-env must be stored verbatim"
    );
    assert_eq!(
        fixture.config()["api_key_env"],
        "CUSTOM_MINIMAX_KEY",
        "the explicit name must be persisted, not just echoed in the receipt"
    );

    // 同一次调用里同时给出凭证种类与显式变量名时，显式名字优先。
    let both = succeeded(&fixture.run(&[
        "speech",
        "profile",
        "set",
        "--provider",
        "minimax",
        "--voice-id",
        MINIMAX_VOICE_ID,
        "--credential",
        "subscription",
        "--api-key-env",
        "CUSTOM_MINIMAX_KEY",
        "--json",
    ]));
    assert_eq!(both["receipt"]["credential"], "subscription");
    assert_eq!(
        both["receipt"]["api_key_env"], "CUSTOM_MINIMAX_KEY",
        "an explicit --api-key-env given together with --credential must still win"
    );
}

#[test]
fn a_credential_kind_the_provider_does_not_offer_is_rejected_before_any_network_call() {
    let fixture = Fixture::new();
    // 先把 provider 定在 MiniMax，再单独验证 SenseAudio：显式 `--provider senseaudio`
    // 才能让这条规则针对 SenseAudio 生效。
    switch_to_minimax(&fixture);
    let before = fixture.config();

    let provider = PythonMockProvider::start(&["--provider", "minimax"]);

    let rejected = failed(&fixture.run_with(
        &[
            "speech",
            "profile",
            "set",
            "--provider",
            "senseaudio",
            "--voice-id",
            "male_0004_a",
            "--credential",
            "subscription",
            "--json",
        ],
        &provider,
        Some(TEST_KEY),
    ));
    assert_eq!(
        rejected["error"]["code"], "SPEECH_PROFILE_INVALID",
        "SenseAudio has a single Bearer credential: accepting --credential subscription \
         would tell the user their quota switched when nothing changed"
    );
    assert_eq!(rejected["error"]["details"]["field"], "credential");
    assert_eq!(
        rejected["error"]["details"]["reason"],
        "unsupported_credential"
    );
    assert_stable_error_envelope(&rejected, "profile set (unsupported credential)");

    // 必须在**联网之前**失败：profile set 根本不联网，但 mock 必须证明这条命令
    // 没有因为 provider 覆盖而偷偷发起目录请求。
    assert!(
        provider.voice_requests().is_empty() && provider.tts_requests().is_empty(),
        "a rejected credential must not reach the provider, but the mock saw {:?} / {:?}",
        provider.voice_requests(),
        provider.tts_requests()
    );

    // 必须在**落盘之前**失败：上一次成功的配置原样保留。
    assert_eq!(
        fixture.config(),
        before,
        "a rejected credential must not modify the stored configuration"
    );
}

#[test]
fn an_unknown_credential_kind_is_rejected_before_anything_is_written() {
    let fixture = Fixture::new();

    for bad in ["prepaid", "api-point", "points", ""] {
        let rejected = failed(&fixture.run(&[
            "speech",
            "profile",
            "set",
            "--provider",
            "minimax",
            "--voice-id",
            MINIMAX_VOICE_ID,
            "--credential",
            bad,
            "--json",
        ]));
        assert_eq!(
            rejected["error"]["code"], "SPEECH_PROFILE_INVALID",
            "`--credential {bad}` must be rejected with a stable code"
        );
        assert_eq!(rejected["error"]["details"]["field"], "credential");
        assert_eq!(rejected["error"]["details"]["reason"], "invalid_credential");
    }

    assert!(
        !fixture.config_path().exists(),
        "rejected credential kinds must not write a profile"
    );
}

#[test]
fn an_unknown_provider_name_is_rejected_by_profile_set_and_by_the_voices_preview() {
    let fixture = Fixture::new();

    let set = failed(&fixture.run(&[
        "speech",
        "profile",
        "set",
        "--voice-id",
        "male_0004_a",
        "--provider",
        "elevenlabs",
        "--json",
    ]));
    assert_eq!(set["error"]["code"], "SPEECH_PROFILE_INVALID");
    assert_eq!(set["error"]["details"]["field"], "provider");
    assert_eq!(set["error"]["details"]["reason"], "unsupported_provider");
    assert_stable_error_envelope(&set, "profile set (unknown provider)");

    let voices = failed(&fixture.run(&["speech", "voices", "--provider", "elevenlabs", "--json"]));
    assert_eq!(voices["error"]["code"], "SPEECH_PROFILE_INVALID");
    assert_eq!(voices["error"]["details"]["field"], "provider");
    assert_eq!(voices["error"]["details"]["reason"], "unsupported_provider");

    assert!(
        !fixture.config_path().exists(),
        "an unknown provider must not create a configuration"
    );
}

#[test]
fn previewing_the_minimax_catalog_is_read_only_and_leaves_the_stored_profile_untouched() {
    let fixture = Fixture::new();
    let provider = PythonMockProvider::start(&["--provider", "minimax"]);

    // 切换前先存一份 SenseAudio Profile：预览之后它必须原样还在。
    succeeded(&fixture.run(&[
        "speech",
        "profile",
        "set",
        "--voice-id",
        "male_0004_a",
        "--json",
    ]));
    let before = fixture.config();

    let value = succeeded(&fixture.run_with(
        &["speech", "voices", "--provider", "minimax", "--json"],
        &provider,
        Some(TEST_KEY),
    ));

    assert_eq!(value["receipt"]["provider"], "minimax");
    assert_eq!(value["receipt"]["stale"], false);
    let voices = value["receipt"]["voices"]
        .as_array()
        .expect("voices array")
        .clone();
    assert!(
        voices
            .iter()
            .any(|voice| voice["voice_id"] == MINIMAX_VOICE_ID),
        "the MiniMax preview must list the target channel's voices, got {voices:?}"
    );
    assert!(
        voices
            .iter()
            .all(|voice| voice["provider"] == "minimax" && voice["source_type"] == "system"),
        "every previewed entry must be attributed to the provider actually queried"
    );

    let voice_requests = provider.voice_requests();
    assert_eq!(
        voice_requests.len(),
        1,
        "the preview must ask the catalog endpoint exactly once, got {voice_requests:?}"
    );
    assert_eq!(voice_requests[0]["body_shape"], "voice_type_all");
    assert_eq!(voice_requests[0]["voice_type"], "all");
    assert_eq!(voice_requests[0]["authorization_valid"], true);

    // 只读：`--provider` 覆盖既不写 Voice Profile，也不写 api_key_env / credential。
    assert_eq!(
        fixture.config(),
        before,
        "`speech voices --provider` must not modify the stored configuration"
    );
}

#[test]
fn the_voices_preview_reads_the_wallet_it_was_asked_for() {
    let fixture = Fixture::new();
    let provider = PythonMockProvider::start(&["--provider", "minimax"]);

    // 只有订阅 Key 在环境里。不指定计费方式时 CLI 会去读按量 Key，因此必须报缺 key、
    // 且一个请求都不发：把订阅 Key 当成按量 Key 发出去只会得到一个指向正确变量名的 401。
    let missing = failed(
        &fixture
            .command()
            .env("MINIMAX_API_BASE_URL", &provider.base_url)
            .env("MINIMAX_SUBSCRIPTION_KEY", TEST_KEY)
            .args(["speech", "voices", "--provider", "minimax", "--json"])
            .output()
            .expect("run CLI"),
    );
    assert_eq!(missing["error"]["code"], "SPEECH_AUTH_FAILED");
    assert_eq!(missing["error"]["details"]["reason"], "missing_api_key");
    assert!(
        provider.voice_requests().is_empty(),
        "a missing key must not reach the provider, got {:?}",
        provider.voice_requests()
    );

    // 指定 subscription 后才会真的用订阅 Key 发请求；目录仍然只是预览。
    let value = succeeded(
        &fixture
            .command()
            .env("MINIMAX_API_BASE_URL", &provider.base_url)
            .env("MINIMAX_SUBSCRIPTION_KEY", TEST_KEY)
            .args([
                "speech",
                "voices",
                "--provider",
                "minimax",
                "--credential",
                "subscription",
                "--json",
            ])
            .output()
            .expect("run CLI"),
    );
    assert_eq!(value["receipt"]["provider"], "minimax");
    let requests = provider.voice_requests();
    assert_eq!(requests.len(), 1, "got {requests:?}");
    assert_eq!(
        requests[0]["authorization_valid"], true,
        "the preview must authenticate with the wallet it was asked for"
    );

    assert!(
        !fixture.config_path().exists(),
        "`--credential` is a read-only override and must not create a configuration"
    );
}

#[test]
fn a_credential_kind_is_rejected_by_the_voices_preview_where_it_does_not_apply() {
    let fixture = Fixture::new();

    // SenseAudio 只有一个钱包：静默接受会让用户以为配额切了，实际毫无作用。
    let rejected = failed(&fixture.run(&[
        "speech",
        "voices",
        "--provider",
        "senseaudio",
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
    assert_stable_error_envelope(&rejected, "speech voices (unsupported credential)");
}

#[test]
fn the_voices_preview_reports_a_minimax_authorization_failure_as_a_stable_code() {
    let fixture = Fixture::new();
    let provider = PythonMockProvider::start(&["--provider", "minimax"]);

    // 注入一个无效的 key：mock 返回 401，必须映射成稳定的鉴权失败而不是笼统失败。
    let rejected = failed(&fixture.run_with(
        &["speech", "voices", "--provider", "minimax", "--json"],
        &provider,
        Some("wrong-key"),
    ));
    assert_eq!(rejected["error"]["code"], "SPEECH_AUTH_FAILED");
    assert_eq!(
        rejected["error"]["details"]["provider"], "minimax",
        "the failure envelope must name the channel that actually failed; it used to say \
         `senseaudio` for every provider"
    );
    assert_stable_error_envelope(&rejected, "speech voices (unauthorized)");

    assert!(
        !fixture.config_path().exists(),
        "a failed preview must not write a configuration"
    );
}

#[test]
fn an_exhausted_minimax_quota_is_a_documented_stable_code_rather_than_an_unknown_result() {
    let fixture = Fixture::new();
    let provider = PythonMockProvider::start(&[
        "--provider",
        "minimax",
        "--catalog-base-resp-status-code",
        "2056",
    ]);

    let rejected = failed(&fixture.run_with(
        &["speech", "voices", "--provider", "minimax", "--json"],
        &provider,
        Some(TEST_KEY),
    ));

    assert_eq!(
        rejected["error"]["code"], "SPEECH_QUOTA_EXHAUSTED",
        "`base_resp.status_code = 2056` is an exhausted M Plan allowance: the user can \
         act on it (top up / switch credential / wait), so it must not collapse into a \
         generic provider failure"
    );
    assert_ne!(
        rejected["error"]["code"], "SPEECH_RESULT_UNKNOWN",
        "a quota rejection is a definitive failure, not an unknown result: labelling it \
         unknown would force the user into a regenerate flow that can never succeed"
    );
    assert_eq!(rejected["error"]["details"]["reason"], "quota_exhausted");
    assert_stable_error_envelope(&rejected, "speech voices (quota exhausted)");
}

#[test]
fn the_minimax_catalog_request_shape_is_the_documented_one_and_carries_no_control_fields() {
    let fixture = Fixture::new();
    let provider = PythonMockProvider::start(&["--provider", "minimax"]);

    let value = succeeded(&fixture.run_with(
        &["speech", "voices", "--provider", "minimax", "--json"],
        &provider,
        Some(TEST_KEY),
    ));

    let voice_requests = provider.voice_requests();
    assert_eq!(voice_requests.len(), 1);
    // 目录请求固定为 `{"voice_type":"all"}`；多一个键就是一次未经验证的供应商契约变更。
    assert_eq!(voice_requests[0]["body_shape"], "voice_type_all");
    assert_eq!(voice_requests[0]["voice_type"], "all");

    // MiniMax 的目录不返回 emotion/style 标签：它的情感是请求参数而不是目录属性，
    // 因此这里不会出现供应商自带的展示标签。
    for voice in value["receipt"]["voices"].as_array().expect("voices") {
        assert_eq!(voice["emotion_label"], Value::Null);
        assert_eq!(voice["style_label"], Value::Null);
    }
}

#[test]
fn generating_through_the_minimax_channel_reaches_the_provider_with_no_emotion_or_style() {
    let fixture = Fixture::new();
    let provider = PythonMockProvider::start(&["--provider", "minimax"]);
    switch_to_minimax(&fixture);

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
    assert_eq!(generate["profile"]["provider"], "minimax");
    assert_eq!(generate["source"], "provider");

    // The catalog must be looked up under the profile's own provider. Hardcoding
    // the first provider here made `verify_voice` see a catalog belonging to a
    // different provider and refuse to generate at all -- with
    // SPEECH_VOICE_UNAVAILABLE, which points the reader at the voice rather
    // than at the real cause.
    let requests = provider.tts_requests();
    assert_eq!(
        requests.len(),
        1,
        "exactly one billable synthesis request is expected, got {requests:?}"
    );
    let request = &requests[0];
    assert_eq!(request["voice_id"], MINIMAX_VOICE_ID);
    assert_eq!(request["model"], MINIMAX_MODEL);
    assert_eq!(request["stream"], false);

    // Emotion and style stay display-only on this channel: the model picks its
    // own, and sending them would tie a clip's identity to one model version.
    assert!(
        !request
            .as_object()
            .unwrap()
            .keys()
            .any(|key| key == "emotion" || key == "style"),
        "the request must not carry emotion/style: {request:?}"
    );
    // 用量是供应商回传的记账字段，本地不推算；这里只确认它被原样带回收据。
    assert!(
        generate["provider"]["usage_characters"].is_number(),
        "the provider's own usage figure must be reported, not recomputed: {generate:?}"
    );
}

#[test]
fn no_minimax_secret_ever_reaches_the_speech_state_root_or_the_command_output() {
    let fixture = Fixture::new();

    for credential in ["api_points", "subscription"] {
        let output = fixture
            .command()
            .env("MINIMAX_API_KEY", SECRET_CANARY)
            .env("MINIMAX_SUBSCRIPTION_KEY", SECRET_CANARY)
            .args([
                "speech",
                "profile",
                "set",
                "--provider",
                "minimax",
                "--voice-id",
                MINIMAX_VOICE_ID,
                "--credential",
                credential,
                "--json",
            ])
            .output()
            .expect("run CLI");
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            !combined.contains(SECRET_CANARY),
            "`--credential {credential}` leaked the API key into the command output"
        );

        let shown = fixture
            .command()
            .env("MINIMAX_API_KEY", SECRET_CANARY)
            .env("MINIMAX_SUBSCRIPTION_KEY", SECRET_CANARY)
            .args(["speech", "profile", "show", "--json"])
            .output()
            .expect("run CLI");
        let shown_text = String::from_utf8_lossy(&shown.stdout).into_owned();
        assert!(
            !shown_text.contains(SECRET_CANARY),
            "`speech profile show` leaked the API key"
        );
        // 回执给出的是环境变量名，不是密钥值。
        assert!(
            shown_text.contains("MINIMAX_"),
            "the receipt must still name the environment variable it reads"
        );
    }

    let files = fixture.speech_root_files();
    assert!(!files.is_empty(), "set must persist a config file");
    for (path, bytes) in files {
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !text.contains(SECRET_CANARY),
            "speech state file {} persisted the API key",
            path.display()
        );
    }

    // 配置只保存稳定的凭证种类字符串与变量名。
    let config = fixture.config();
    assert!(
        ["api_points", "subscription"].contains(&config["credential"].as_str().unwrap()),
        "only the stable credential kind string may be persisted, got {config:?}"
    );
    assert!(config["api_key_env"]
        .as_str()
        .expect("api_key_env")
        .starts_with("MINIMAX_"));
}

#[test]
fn a_stored_configuration_without_a_credential_field_still_loads_as_api_points() {
    let fixture = Fixture::new();
    std::fs::create_dir_all(fixture.speech_root()).expect("speech root");

    // 首版写下的配置没有 `credential` 字段：读回来必须是按量计费，不能读不出来。
    fs::write(
        fixture.config_path(),
        r#"{
  "schema_version": 1,
  "api_key_env": "SENSEAUDIO_API_KEY",
  "voice_profile": {
    "provider": "senseaudio",
    "model": "sensenova-tts-2.0",
    "voice_id": "male_0004_a",
    "emotion_label": null,
    "style_label": null,
    "speed_x100": 100,
    "volume_x100": 100,
    "pitch": 0,
    "verification_status": "unverified",
    "verified_at": null,
    "audio": { "format": "mp3", "sample_rate": 32000, "bitrate": 128000, "channel": 2 }
  }
}"#,
    )
    .expect("seed legacy config");

    let value = succeeded(&fixture.run(&["speech", "profile", "show", "--json"]));
    assert_eq!(
        value["receipt"]["credential"], "api_points",
        "a configuration written before credential kinds existed must default to api_points"
    );
    assert_eq!(value["receipt"]["profile"]["provider"], "senseaudio");
    assert_eq!(value["receipt"]["api_key_env"], "SENSEAUDIO_API_KEY");
}

#[test]
fn the_stored_configuration_keeps_the_credential_kind_alongside_the_profile() {
    let fixture = Fixture::new();
    switch_to_minimax(&fixture);

    succeeded(&fixture.run(&[
        "speech",
        "profile",
        "set",
        "--provider",
        "minimax",
        "--voice-id",
        MINIMAX_VOICE_ID,
        "--credential",
        "subscription",
        "--json",
    ]));

    let config = fixture.config();
    let mut keys: Vec<&str> = config
        .as_object()
        .expect("config object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "api_key_env",
            "cache_budget_bytes",
            "credential",
            "schema_version",
            "voice_profile"
        ],
        "the configuration document must keep its allowlisted non-secret shape"
    );

    // `speech profile reset` 只重置 Profile，凭证种类与变量名保持不变：它们描述的是
    // 「这台机器用哪种钱包付费」，不是音色身份。
    let reset = succeeded(&fixture.run(&["speech", "profile", "reset", "--json"]));
    assert_eq!(reset["receipt"]["profile"]["voice_id"], "male_0004_a");
    assert_eq!(reset["receipt"]["api_key_env"], "MINIMAX_SUBSCRIPTION_KEY");

    assert_eq!(
        reset["receipt"]["credential"], "subscription",
        "reset redraws the voice, not the wallet: the reader still pays through the same \
         subscription key afterwards"
    );
}
