//! `background` 子命令的 Machine JSON 契约。
//!
//! 语音链路有 `speech_contract_lock_cli.rs` 锁错误码；背景生成是新链路，同样需要一份
//! 端到端契约，否则「模块单测都过、CLI 组合起来变了」不会被发现。这里锁四件事：
//!
//! 1. 每个叶命令都有 `--help`；
//! 2. `--json` 成功只写 stdout、失败只写 stderr，两边都带 `schema_version`；
//! 3. 稳定错误码与 `details`（`provider`/`api_key_env`/`unknown_result`）不漂移；
//! 4. 缓存命中不发请求、密钥不落盘不出现在输出里。
//!
//! 沿用既有约定：进程内 TCP mock provider（计数每个连接）、注入 `HOME` 隔离状态根、
//! 移除全部代理变量让请求只能直达 mock。

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration as StdDuration;
use tempfile::TempDir;

/// 测试密钥；断言它不出现在输出里，也不落盘。
const TEST_KEY: &str = "ms-background-contract-test-key";

/// mock 收到的一次请求。
#[derive(Debug, Clone)]
struct Recorded {
    method: String,
    path: String,
    authorization: Option<String>,
}

/// 进程内 mock：按路径返回预设响应。
struct MockProvider {
    url: String,
    records: Arc<Mutex<Vec<Recorded>>>,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

/// mock 的行为。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Behaviour {
    /// 正常：提交 → 轮询成功 → 下载图片。
    Succeeds,
    /// 提交直接被拒（模拟尺寸越界）。
    RejectsSubmit,
}

impl MockProvider {
    fn serve(behaviour: Behaviour) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind mock");
        let address = listener.local_addr().expect("mock address");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");
        let records = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let png = Arc::new(solid_png());
        let base = format!("http://{address}");
        let base_for_thread = base.clone();
        let records_for_thread = Arc::clone(&records);
        let stop_for_thread = Arc::clone(&stop);

        // 每个连接一个线程：`handle` 要读满 body 再优雅关闭，单个连接不能阻塞 accept，
        // 否则并行跑测试时别的客户端会等出 transport 错误。
        let join = thread::spawn(move || {
            while !stop_for_thread.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let base = base_for_thread.clone();
                        let png = Arc::clone(&png);
                        let records = Arc::clone(&records_for_thread);
                        thread::spawn(move || {
                            handle(stream, behaviour, &base, &png, &records);
                        });
                    }
                    Err(ref error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(StdDuration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            url: base,
            records,
            stop,
            join: Some(join),
        }
    }

    fn connections(&self) -> usize {
        self.records.lock().expect("records").len()
    }

    fn paths(&self) -> Vec<String> {
        self.records
            .lock()
            .expect("records")
            .iter()
            .map(|record| record.path.clone())
            .collect()
    }
}

impl Drop for MockProvider {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn handle(
    mut stream: TcpStream,
    behaviour: Behaviour,
    base: &str,
    png: &Arc<Vec<u8>>,
    records: &Arc<Mutex<Vec<Recorded>>>,
) {
    stream
        .set_read_timeout(Some(StdDuration::from_secs(5)))
        .expect("read timeout");
    // 必须读完整请求（头 + Content-Length 指定的 body）再回包。
    //
    // 之前读到 `\r\n\r\n` 就回包并关闭连接：客户端此时可能还在写 JSON body，
    // 会收到 RST，表现为偶发的 `transport_failed`（本机 4 次里挂 1 次，
    // macOS runner 上直接把整个 Run Rust tests 步骤判红）。
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 1024];
    let mut header_end: Option<usize> = None;
    let mut content_length = 0_usize;
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                buffer.extend_from_slice(&chunk[..read]);
                if header_end.is_none() {
                    if let Some(position) = buffer
                        .windows(4)
                        .position(|window| window == b"\r\n\r\n")
                    {
                        let end = position + 4;
                        header_end = Some(end);
                        content_length = content_length_of(&buffer[..end]);
                    }
                }
                if let Some(end) = header_end {
                    if buffer.len() >= end + content_length {
                        break;
                    }
                }
            }
            Err(_) => break,
        }
    }
    let text = String::from_utf8_lossy(&buffer).to_string();
    let mut lines = text.lines();
    let request_line = lines.next().unwrap_or_default();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let path = parts.next().unwrap_or_default().to_string();
    // hyper 发的是小写头名，所以按名字比较而不是按字面量前缀。
    let authorization = lines.find_map(|line| {
        let (name, value) = line.split_once(':')?;
        (name.eq_ignore_ascii_case("authorization")).then(|| value.trim().to_string())
    });

    records.lock().expect("records").push(Recorded {
        method: method.clone(),
        path: path.clone(),
        authorization,
    });

    let (status, content_type, body): (&str, &str, Vec<u8>) = match (behaviour, path.as_str()) {
        (Behaviour::RejectsSubmit, "/v1/images/generations") => (
            "400 Bad Request",
            "application/json",
            br#"{"errors":{"message":"height must be integer in [64,2048]"}}"#.to_vec(),
        ),
        (_, "/v1/images/generations") => (
            "200 OK",
            "application/json",
            br#"{"task_status":"PENDING","task_id":"task-1","request_id":"req-1"}"#.to_vec(),
        ),
        (_, "/v1/tasks/task-1") => (
            "200 OK",
            "application/json",
            format!(
                "{{\"task_status\":\"SUCCEED\",\"output_images\":[\"{base}/img.png\"],\"request_id\":\"req-1\"}}"
            )
            .into_bytes(),
        ),
        (_, "/img.png") => ("200 OK", "image/png", png.to_vec()),
        _ => (
            "404 Not Found",
            "application/json",
            format!(
                "{{\"errors\":{{\"message\":\"mock got: {method} {path}\"}}}}"
            )
            .into_bytes(),
        ),
    };

    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.write_all(&body);
    let _ = stream.flush();
    // 先关写端再读空输入：直接 drop 会在接收缓冲还有数据时发 RST。
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let mut sink = [0_u8; 256];
    while matches!(stream.read(&mut sink), Ok(read) if read > 0) {}
}

/// 从请求头里取 `Content-Length`；没有就当 0。
fn content_length_of(headers: &[u8]) -> usize {
    let text = String::from_utf8_lossy(headers);
    for line in text.lines() {
        let Some((name, value)) = line.split_once(':') else { continue };
        if name.eq_ignore_ascii_case("content-length") {
            return value.trim().parse().unwrap_or(0);
        }
    }
    0
}

/// 一张纯奶油色 1536×2048 PNG：够真实（要过缩放与分析），体积又小。
fn solid_png() -> Vec<u8> {
    use image::{ImageOutputFormat, Rgb, RgbImage};
    let image = RgbImage::from_pixel(1536, 2048, Rgb([238, 232, 219]));
    let mut buffer = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(image)
        .write_to(&mut buffer, ImageOutputFormat::Png)
        .expect("encode png");
    buffer.into_inner()
}

/// 隔离的 HOME。
struct Sandbox {
    home: TempDir,
}

impl Sandbox {
    fn new() -> Self {
        Self {
            home: TempDir::new().expect("temp home"),
        }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_apple-books-exporter"));
        command.env("HOME", self.home.path());
        for name in [
            "MODELSCOPE_API_KEY",
            "MODELSCOPE_API_BASE_URL",
            "MINIMAX_IMAGE_API_KEY",
            "MINIMAX_API_KEY",
            "MINIMAX_API_BASE_URL",
            "HTTP_PROXY",
            "http_proxy",
            "HTTPS_PROXY",
            "https_proxy",
            "ALL_PROXY",
            "all_proxy",
            "NO_PROXY",
            "no_proxy",
        ] {
            command.env_remove(name);
        }
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().expect("run CLI")
    }

    fn run_against(&self, args: &[&str], provider: &MockProvider, key: Option<&str>) -> Output {
        let mut command = self.command();
        command
            .args(args)
            .env("MODELSCOPE_API_BASE_URL", &provider.url);
        if let Some(key) = key {
            command.env("MODELSCOPE_API_KEY", key);
        }
        command.output().expect("run CLI")
    }

    fn backgrounds_root(&self) -> PathBuf {
        self.home
            .path()
            .join("Library/Application Support/books-exporter/backgrounds")
    }

    fn index_path(&self) -> PathBuf {
        self.backgrounds_root().join("index.json")
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

fn parse_stdout(output: &Output) -> Value {
    serde_json::from_str(stdout(output).trim()).unwrap_or_else(|error| {
        panic!(
            "stdout 不是 JSON（{error}）：{}\nstderr：{}",
            stdout(output),
            stderr(output)
        )
    })
}

fn parse_stderr(output: &Output) -> Value {
    serde_json::from_str(stderr(output).trim())
        .unwrap_or_else(|error| panic!("stderr 不是 JSON（{error}）：{}", stderr(output)))
}

/// 递归读取目录里所有文件内容，用于 canary 断言。
fn all_file_bytes(root: &Path) -> Vec<u8> {
    let mut collected = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return collected;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collected.extend(all_file_bytes(&path));
        } else if let Ok(bytes) = std::fs::read(&path) {
            collected.extend(bytes);
        }
    }
    collected
}

#[test]
fn every_background_leaf_command_has_help() {
    let sandbox = Sandbox::new();
    for leaf in [
        "generate",
        "prompt",
        "list",
        "rename",
        "delete",
        "reanalyze",
        "analyze",
    ] {
        let output = sandbox.run(&["background", leaf, "--help"]);
        assert!(
            output.status.success(),
            "background {leaf} --help 失败：{}",
            stderr(&output)
        );
        assert!(
            stdout(&output).contains("--json"),
            "background {leaf} 应声明 --json"
        );
    }
}

#[test]
fn prompt_is_offline_and_reports_schema_version_on_stdout_only() {
    let sandbox = Sandbox::new();
    let provider = MockProvider::serve(Behaviour::Succeeds);
    let output = sandbox.run_against(&["background", "prompt", "--json"], &provider, None);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).is_empty(), "成功不应写 stderr");
    let value = parse_stdout(&output);
    assert_eq!(value["schema_version"], json!(1));
    assert!(value["prompt"].as_str().unwrap().contains("No text"));
    assert_eq!(provider.connections(), 0, "prompt 不该联网");
}

#[test]
fn a_generation_round_trip_writes_the_png_and_the_index() {
    let sandbox = Sandbox::new();
    let provider = MockProvider::serve(Behaviour::Succeeds);
    let output = sandbox.run_against(
        &["background", "generate", "--style", "paper", "--json"],
        &provider,
        Some(TEST_KEY),
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).is_empty(), "成功不应写 stderr");

    let value = parse_stdout(&output);
    assert_eq!(value["schema_version"], json!(1));
    let receipt = &value["receipt"];
    assert_eq!(receipt["operation"], json!("background_generate"));
    assert_eq!(receipt["cached"], json!(false));
    let background = &receipt["background"];
    assert_eq!(background["provider"], json!("modelscope"));
    assert_eq!(background["size"], json!("1536x2048"));
    assert_eq!(background["text_color"], json!("#141414"));
    assert_eq!(background["meets_contract"], json!(true));
    assert_eq!(background["scrim"], json!(0.0));

    let path = PathBuf::from(background["path"].as_str().expect("path"));
    assert!(path.is_file(), "PNG 应落盘：{}", path.display());
    let bytes = std::fs::read(&path).expect("read png");
    assert_eq!(&bytes[1..4], b"PNG", "落盘的应是 PNG");
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    assert_eq!((width, height), (1200, 1600), "落盘尺寸应为画布尺寸");

    let index = std::fs::read_to_string(sandbox.index_path()).expect("index.json");
    assert!(index.contains("\"id\""), "索引应记录条目 ID");
    assert!(index.contains("paper"), "索引应记录实际提示词");

    // 三次连接：提交、轮询、下载。
    assert_eq!(provider.connections(), 3);
    assert_eq!(
        provider.paths(),
        vec![
            "/v1/images/generations".to_string(),
            "/v1/tasks/task-1".to_string(),
            "/img.png".to_string()
        ]
    );
}

#[test]
fn the_second_identical_prompt_is_served_from_cache_without_a_request() {
    let sandbox = Sandbox::new();
    let provider = MockProvider::serve(Behaviour::Succeeds);
    let args = ["background", "generate", "--style", "stone", "--json"];
    let first = sandbox.run_against(&args, &provider, Some(TEST_KEY));
    assert!(first.status.success(), "{}", stderr(&first));
    let connections_after_first = provider.connections();

    let second = sandbox.run_against(&args, &provider, Some(TEST_KEY));
    assert!(second.status.success(), "{}", stderr(&second));
    let value = parse_stdout(&second);
    assert_eq!(value["receipt"]["cached"], json!(true));
    assert_eq!(value["receipt"]["elapsed_ms"], json!(0));
    assert_eq!(
        provider.connections(),
        connections_after_first,
        "命中缓存不得再请求供应商"
    );
}

#[test]
fn a_missing_key_is_an_auth_failure_naming_the_variable_without_network() {
    let sandbox = Sandbox::new();
    let provider = MockProvider::serve(Behaviour::Succeeds);
    let output = sandbox.run_against(&["background", "generate", "--json"], &provider, None);
    assert!(!output.status.success());
    assert!(stdout(&output).is_empty(), "失败不应写 stdout");
    let value = parse_stderr(&output);
    assert_eq!(value["schema_version"], json!(1));
    assert_eq!(value["error"]["code"], json!("IMAGE_AUTH_FAILED"));
    assert_eq!(
        value["error"]["details"]["api_key_env"],
        json!("MODELSCOPE_API_KEY")
    );
    assert_eq!(value["error"]["details"]["provider"], json!("modelscope"));
    assert!(
        value["error"]["remediation"]
            .as_str()
            .unwrap()
            .contains("MODELSCOPE_API_KEY"),
        "remediation 应点名变量"
    );
    assert_eq!(provider.connections(), 0, "缺 key 不该发请求");
}

#[test]
fn a_rejected_size_is_reported_as_image_rejected() {
    let sandbox = Sandbox::new();
    let provider = MockProvider::serve(Behaviour::RejectsSubmit);
    let output = sandbox.run_against(
        &["background", "generate", "--size", "1760x2368", "--json"],
        &provider,
        Some(TEST_KEY),
    );
    assert!(!output.status.success());
    let value = parse_stderr(&output);
    assert_eq!(
        value["error"]["code"],
        json!("IMAGE_REJECTED"),
        "stderr={}",
        stderr(&output)
    );
    assert_eq!(
        value["error"]["details"]["reason"],
        json!("request_rejected")
    );
    assert_eq!(value["error"]["details"]["unknown_result"], json!(false));
    assert_eq!(provider.connections(), 1, "被拒的提交只应有一次请求");
}

#[test]
fn the_secret_never_reaches_output_or_disk() {
    let sandbox = Sandbox::new();
    let provider = MockProvider::serve(Behaviour::Succeeds);
    let output = sandbox.run_against(
        &["background", "generate", "--style", "paper", "--json"],
        &provider,
        Some(TEST_KEY),
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let combined = format!("{}{}", stdout(&output), stderr(&output));
    assert!(!combined.contains(TEST_KEY), "密钥不得出现在输出里");
    assert!(!combined.contains("Bearer"), "输出不得回显请求头");

    let disk = all_file_bytes(sandbox.home.path());
    assert!(
        !disk
            .windows(TEST_KEY.len())
            .any(|window| window == TEST_KEY.as_bytes()),
        "密钥不得落盘"
    );
    // 只有供应商 API 需要凭证；图片链接是对象存储的签名 URL，不带 Authorization。
    let records = provider.records.lock().expect("records").clone();
    let api_requests: Vec<_> = records
        .iter()
        .filter(|record| record.path.starts_with("/v1/"))
        .collect();
    assert_eq!(api_requests.len(), 2, "提交与轮询各一次");
    for record in api_requests {
        assert_eq!(
            record.authorization.as_deref(),
            Some(format!("Bearer {TEST_KEY}").as_str()),
            "API 请求应带密钥"
        );
    }
    let download = records
        .iter()
        .find(|record| record.path == "/img.png")
        .expect("下载请求");
    assert_eq!(download.authorization, None, "下载不该带凭证");
}

#[test]
fn list_rename_delete_share_the_generate_envelope() {
    let sandbox = Sandbox::new();
    let provider = MockProvider::serve(Behaviour::Succeeds);
    let generated = sandbox.run_against(
        &[
            "background",
            "generate",
            "--style",
            "paper",
            "--title",
            "旧名",
            "--json",
        ],
        &provider,
        Some(TEST_KEY),
    );
    assert!(generated.status.success(), "{}", stderr(&generated));
    let id = parse_stdout(&generated)["receipt"]["background"]["id"]
        .as_str()
        .expect("id")
        .to_string();

    let listed = sandbox.run(&["background", "list", "--json"]);
    assert!(listed.status.success(), "{}", stderr(&listed));
    let value = parse_stdout(&listed);
    assert_eq!(value["schema_version"], json!(1));
    assert_eq!(value["backgrounds"][0]["id"], json!(id));

    let renamed = sandbox.run(&["background", "rename", &id, "新名", "--json"]);
    assert!(renamed.status.success(), "{}", stderr(&renamed));
    let value = parse_stdout(&renamed);
    assert_eq!(value["schema_version"], json!(1));
    assert_eq!(value["receipt"]["operation"], json!("background_rename"));
    assert_eq!(value["receipt"]["background"]["title"], json!("新名"));

    let reanalyzed = sandbox.run(&["background", "reanalyze", &id, "--json"]);
    assert!(reanalyzed.status.success(), "{}", stderr(&reanalyzed));
    let value = parse_stdout(&reanalyzed);
    assert_eq!(value["receipt"]["operation"], json!("background_reanalyze"));
    assert_eq!(
        value["receipt"]["background"]["meets_contract"],
        json!(true)
    );

    let deleted = sandbox.run(&["background", "delete", &id, "--json"]);
    assert!(deleted.status.success(), "{}", stderr(&deleted));
    let value = parse_stdout(&deleted);
    assert_eq!(value["receipt"]["operation"], json!("background_delete"));

    let after = sandbox.run(&["background", "list", "--json"]);
    let value = parse_stdout(&after);
    assert_eq!(value["backgrounds"].as_array().unwrap().len(), 0);
    let store_root = PathBuf::from(value["store_root"].as_str().unwrap());
    assert!(store_root.join("index.json").is_file(), "索引文件应仍在");
}

#[test]
fn deleting_an_unknown_id_is_a_stable_error_code() {
    let sandbox = Sandbox::new();
    let output = sandbox.run(&["background", "delete", "does-not-exist", "--json"]);
    assert!(!output.status.success());
    assert!(stdout(&output).is_empty());
    let value = parse_stderr(&output);
    assert_eq!(value["error"]["code"], json!("IMAGE_BACKGROUND_NOT_FOUND"));
    assert_eq!(value["error"]["details"]["id"], json!("does-not-exist"));
}

#[test]
fn analyze_is_offline_and_reports_per_region_contrast() {
    let sandbox = Sandbox::new();
    let png = sandbox.home.path().join("input.png");
    std::fs::write(&png, solid_png()).expect("write png");
    let output = sandbox.run(&["background", "analyze", png.to_str().unwrap(), "--json"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let value = parse_stdout(&output);
    assert_eq!(value["schema_version"], json!(1));
    assert_eq!(value["meets_contract"], json!(true));
    assert_eq!(value["text_color"], json!("#141414"));
    let regions = value["regions"].as_array().expect("regions");
    assert_eq!(regions.len(), 3);
    assert_eq!(regions[0]["name"], json!("primary"));
}
