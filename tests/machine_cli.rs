use rusqlite::{params, Connection};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::Arc;
use tempfile::TempDir;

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

        let annotation_db = annotation_dir.join("annotations.sqlite");
        let annotation_conn = Connection::open(annotation_db).expect("annotation database");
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
                "INSERT INTO ZAEANNOTATION VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0)",
                params![
                    41,
                    "book-1",
                    "高亮正文",
                    "我的笔记",
                    "epubcfi(/6/10[Section0003.xhtml]!/4/82/1,:0,:44)",
                    60.0,
                    3
                ],
            )
            .expect("annotation row");
        annotation_conn
            .execute(
                "INSERT INTO ZAEANNOTATION VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0)",
                params![
                    42,
                    "book-1",
                    "只有高亮",
                    Option::<String>::None,
                    "epubcfi(/6/12[chapter5.xhtml]!/4/2)",
                    120.0,
                    3
                ],
            )
            .expect("highlight row");

        let library_db = library_dir.join("library.sqlite");
        let library_conn = Connection::open(library_db).expect("library database");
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
                "INSERT INTO ZBKLIBRARYASSET VALUES (1, 'book-1', '测试书', '测试作者', '测试书')",
                [],
            )
            .expect("library row");

        Self { home }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_apple-books-exporter"))
            .args(args)
            .env("HOME", self.home.path())
            .output()
            .expect("run CLI")
    }

    fn home(&self) -> &Path {
        self.home.path()
    }

    fn output_dir(&self) -> PathBuf {
        self.home().join("exports")
    }
}

#[test]
fn annotations_json_returns_normalized_machine_dtos() {
    let fixture = Fixture::new();

    let output = fixture.run(&["annotations", "--asset-id", "book-1", "--json"]);

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    let value: Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON only");
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["asset_id"], "book-1");
    assert_eq!(value["title"], "测试书");
    assert_eq!(value["annotations"][0]["id"], "annotation-41");
    assert_eq!(value["annotations"][0]["type"], "note");
    assert_eq!(value["annotations"][0]["content_text"], "高亮正文");
    assert_eq!(value["annotations"][0]["note_text"], "我的笔记");
    assert_eq!(value["annotations"][0]["chapter_title"], "第3章");
    assert_eq!(
        value["annotations"][0]["location"],
        "epubcfi(/6/10[Section0003.xhtml]!/4/82/1,:0,:44)"
    );
    assert_eq!(
        value["annotations"][0]["created_at"],
        "2001-01-01T00:01:00Z"
    );
}

#[test]
fn invalid_asset_id_is_structured_json_on_stderr() {
    let fixture = Fixture::new();

    let output = fixture.run(&["annotations", "--asset-id", "missing-book", "--json"]);

    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let value: Value = serde_json::from_slice(&output.stderr).expect("stderr is JSON only");
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["error"]["code"], "INVALID_ASSET_ID");
    assert!(value["error"]["message"]
        .as_str()
        .unwrap()
        .contains("missing-book"));
}

#[test]
fn annotations_json_without_asset_id_is_structured_json_on_stderr() {
    let fixture = Fixture::new();

    let output = fixture.run(&["annotations", "--json"]);

    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let value: Value = serde_json::from_slice(&output.stderr).expect("stderr is JSON only");
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["error"]["code"], "INVALID_ASSET_ID");
    assert!(value["error"]["remediation"]
        .as_str()
        .unwrap()
        .contains("list --json"));
}

#[test]
fn export_modes_reject_conflicting_arguments_instead_of_ignoring_them() {
    let fixture = Fixture::new();

    let machine = fixture.run(&["export", "1", "--asset-id", "book-1", "--json"]);
    assert!(!machine.status.success());
    assert!(machine.stdout.is_empty());
    let machine_error: Value =
        serde_json::from_slice(&machine.stderr).expect("structured machine error JSON");
    assert_eq!(machine_error["error"]["code"], "INVALID_ARGUMENT");

    let human_asset_id = fixture.run(&["export", "--asset-id", "book-1"]);
    assert!(!human_asset_id.status.success());
    assert!(String::from_utf8_lossy(&human_asset_id.stderr).contains("--json"));

    let human_overwrite = fixture.run(&["export", "1", "--overwrite"]);
    assert!(!human_overwrite.status.success());
    assert!(String::from_utf8_lossy(&human_overwrite.stderr).contains("--overwrite"));
}

#[test]
fn export_json_writes_markdown_and_returns_receipt() {
    let fixture = Fixture::new();
    let output_dir = fixture.output_dir();
    let output_dir_arg = output_dir.to_string_lossy().into_owned();

    let output = fixture.run(&[
        "export",
        "--asset-id",
        "book-1",
        "--json",
        "--output",
        &output_dir_arg,
        "--format",
        "markdown",
    ]);

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    let value: Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON only");
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["receipt"]["asset_id"], "book-1");
    assert_eq!(value["receipt"]["title"], "测试书");
    assert_eq!(value["receipt"]["annotation_count"], 2);
    assert_eq!(value["receipt"]["format"], "markdown");
    assert_eq!(value["receipt"]["output_directory"], output_dir_arg);

    let generated = value["receipt"]["generated_files"][0]
        .as_str()
        .expect("generated file path");
    let content = std::fs::read_to_string(generated).expect("generated Markdown exists");
    assert!(content.contains("# 测试书"));
    assert!(content.contains("> 高亮正文"));
    assert!(content.contains("**笔记**: 我的笔记"));
}

#[test]
fn export_json_keeps_generated_files_inside_selected_output_directory() {
    let fixture = Fixture::new();
    let library_path = fixture
        .home()
        .join("Library/Containers/com.apple.iBooksX/Data/Documents/BKLibrary/library.sqlite");
    let connection = Connection::open(library_path).expect("open library fixture");
    connection
        .execute(
            "UPDATE ZBKLIBRARYASSET SET ZTITLE = '../escaped' WHERE ZASSETID = 'book-1'",
            [],
        )
        .expect("set traversal title");
    drop(connection);

    let output_dir = fixture.output_dir();
    let output_dir_arg = output_dir.to_string_lossy().into_owned();
    let output = fixture.run(&[
        "export",
        "--asset-id",
        "book-1",
        "--json",
        "--output",
        &output_dir_arg,
    ]);

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON only");
    let generated = PathBuf::from(
        value["receipt"]["generated_files"][0]
            .as_str()
            .expect("generated file path"),
    );
    assert!(generated.starts_with(&output_dir));
    assert!(!fixture.home().join("escaped").exists());
}

#[test]
fn export_json_nests_generated_files_in_a_per_book_subdirectory() {
    let fixture = Fixture::new();
    let output_dir = fixture.output_dir();
    let output_dir_arg = output_dir.to_string_lossy().into_owned();

    let output = fixture.run(&[
        "export",
        "--asset-id",
        "book-1",
        "--json",
        "--output",
        &output_dir_arg,
    ]);

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON only");
    let generated = PathBuf::from(
        value["receipt"]["generated_files"][0]
            .as_str()
            .expect("generated file path"),
    );

    // The exporter always nests one directory per book, so a flat *.md glob in
    // the selected output directory finds nothing. Callers must verify the
    // receipt's generated_files paths instead of scanning the output directory.
    let book_dir = generated
        .parent()
        .expect("generated file lives in a per-book directory");
    assert_eq!(
        book_dir.parent(),
        Some(output_dir.as_path()),
        "the per-book directory must sit directly inside the selected output directory"
    );
    assert!(book_dir.is_dir(), "per-book directory must exist on disk");
    assert_eq!(
        book_dir.file_name().and_then(|name| name.to_str()),
        Some("测试书")
    );
    assert_eq!(
        generated.file_name().and_then(|name| name.to_str()),
        Some("测试书.md")
    );

    let flat_markdown_files = std::fs::read_dir(&output_dir)
        .expect("output directory exists after a successful export")
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "md")
        })
        .count();
    assert_eq!(
        flat_markdown_files, 0,
        "no Markdown file sits directly in the selected output directory"
    );
}

#[test]
fn export_json_refuses_existing_file_unless_overwrite_is_explicit() {
    let fixture = Fixture::new();
    let output_dir_arg = fixture.output_dir().to_string_lossy().into_owned();
    let base_args = [
        "export",
        "--asset-id",
        "book-1",
        "--json",
        "--output",
        &output_dir_arg,
    ];
    let first = fixture.run(&base_args);
    assert!(first.status.success());

    let second = fixture.run(&base_args);
    assert!(!second.status.success());
    assert!(second.stdout.is_empty());
    let error: Value = serde_json::from_slice(&second.stderr).expect("structured error JSON");
    assert_eq!(error["error"]["code"], "OUTPUT_FILE_EXISTS");
    assert!(error["error"]["remediation"]
        .as_str()
        .unwrap()
        .contains("--overwrite"));

    let overwritten = fixture.run(&[
        "export",
        "--asset-id",
        "book-1",
        "--json",
        "--output",
        &output_dir_arg,
        "--overwrite",
    ]);
    assert!(
        overwritten.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&overwritten.stderr)
    );
}

#[test]
fn doctor_json_reports_binary_and_database_readiness() {
    let fixture = Fixture::new();

    let output = fixture.run(&["doctor", "--json"]);

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    let value: Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON only");
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["status"], "ok");
    assert_eq!(value["binary"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(value["binary"]["os"].is_string());
    assert!(value["binary"]["architecture"].is_string());
    assert_eq!(value["databases"]["annotation"]["status"], "readable");
    assert_eq!(value["databases"]["library"]["status"], "readable");
    assert!(value["databases"]["annotation"]["path"]
        .as_str()
        .unwrap()
        .ends_with("annotations.sqlite"));
}

#[test]
fn doctor_json_reports_missing_databases_with_stable_error_code() {
    let home = tempfile::tempdir().expect("empty home");

    let output = Command::new(env!("CARGO_BIN_EXE_apple-books-exporter"))
        .args(["doctor", "--json"])
        .env("HOME", home.path())
        .output()
        .expect("run CLI");

    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let value: Value = serde_json::from_slice(&output.stderr).expect("stderr is JSON only");
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["error"]["code"], "DATABASE_NOT_FOUND");
    assert!(value["error"]["remediation"]
        .as_str()
        .unwrap()
        .contains("Apple Books"));
}

#[test]
fn list_json_uses_structured_database_errors() {
    let home = tempfile::tempdir().expect("empty home");

    let output = Command::new(env!("CARGO_BIN_EXE_apple-books-exporter"))
        .args(["list", "--json"])
        .env("HOME", home.path())
        .output()
        .expect("run CLI");

    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let value: Value = serde_json::from_slice(&output.stderr).expect("stderr is JSON only");
    assert_eq!(value["error"]["code"], "DATABASE_NOT_FOUND");
}

#[cfg(unix)]
#[test]
fn doctor_json_reports_full_disk_access_when_database_directory_is_denied() {
    use std::os::unix::fs::PermissionsExt;

    let home = tempfile::tempdir().expect("fixture home");
    let annotation_dir = home
        .path()
        .join("Library/Containers/com.apple.iBooksX/Data/Documents/AEAnnotation");
    std::fs::create_dir_all(&annotation_dir).expect("annotation directory");
    std::fs::set_permissions(&annotation_dir, std::fs::Permissions::from_mode(0o000))
        .expect("deny annotation directory");

    let output = Command::new(env!("CARGO_BIN_EXE_apple-books-exporter"))
        .args(["doctor", "--json"])
        .env("HOME", home.path())
        .output()
        .expect("run CLI");

    std::fs::set_permissions(&annotation_dir, std::fs::Permissions::from_mode(0o700))
        .expect("restore annotation directory");
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let value: Value = serde_json::from_slice(&output.stderr).expect("stderr is JSON only");
    assert_eq!(value["error"]["code"], "FULL_DISK_ACCESS_REQUIRED");
    assert!(value["error"]["remediation"]
        .as_str()
        .unwrap()
        .contains("Full Disk Access"));
}

#[test]
fn doctor_json_reports_unreadable_database_schema() {
    let fixture = Fixture::new();
    let library_path = fixture
        .home()
        .join("Library/Containers/com.apple.iBooksX/Data/Documents/BKLibrary/library.sqlite");
    let connection = Connection::open(library_path).expect("open library fixture");
    connection
        .execute("DROP TABLE ZBKLIBRARYASSET", [])
        .expect("break library schema");
    drop(connection);

    let output = fixture.run(&["doctor", "--json"]);

    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let value: Value = serde_json::from_slice(&output.stderr).expect("stderr is JSON only");
    assert_eq!(value["error"]["code"], "DATABASE_UNREADABLE");
    assert!(value["error"]["remediation"].is_string());
}

#[test]
fn list_json_returns_versioned_book_dtos_only() {
    let fixture = Fixture::new();

    let output = fixture.run(&["list", "--json"]);

    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let value: Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON only");
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["books"][0]["asset_id"], "book-1");
    assert_eq!(value["books"][0]["title"], "测试书");
    assert_eq!(value["books"][0]["author"], "测试作者");
    assert_eq!(value["books"][0]["note_count"], 2);
}

#[test]
fn export_json_defaults_to_home_books_exported_and_obsidian() {
    let fixture = Fixture::new();

    let output = fixture.run(&["export", "--asset-id", "book-1", "--json"]);

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON only");
    assert_eq!(value["receipt"]["format"], "obsidian");
    assert_eq!(
        value["receipt"]["output_directory"],
        fixture
            .home()
            .join("books-exported")
            .to_string_lossy()
            .as_ref()
    );
}

#[test]
fn export_json_rejects_unknown_format_with_structured_error() {
    let fixture = Fixture::new();

    let output = fixture.run(&[
        "export",
        "--asset-id",
        "book-1",
        "--json",
        "--format",
        "unknown",
    ]);

    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let value: Value = serde_json::from_slice(&output.stderr).expect("structured error JSON");
    assert_eq!(value["error"]["code"], "INVALID_ARGUMENT");
    assert!(value["error"]["message"]
        .as_str()
        .unwrap()
        .contains("Unsupported export format"));
}

#[test]
fn list_json_normalizes_missing_author_to_empty_string() {
    let fixture = Fixture::new();
    let library_path = fixture
        .home()
        .join("Library/Containers/com.apple.iBooksX/Data/Documents/BKLibrary/library.sqlite");
    let connection = Connection::open(library_path).expect("open library fixture");
    connection
        .execute(
            "UPDATE ZBKLIBRARYASSET SET ZAUTHOR = NULL WHERE ZASSETID = 'book-1'",
            [],
        )
        .expect("clear author");

    let output = fixture.run(&["list", "--json"]);

    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let value: Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON only");
    assert_eq!(value["books"][0]["author"], "");
}

#[test]
fn human_list_and_positional_export_remain_compatible() {
    let fixture = Fixture::new();
    let list = fixture.run(&["list"]);
    assert!(list.status.success());
    assert!(String::from_utf8_lossy(&list.stdout).contains("测试书"));

    let output_dir_arg = fixture.output_dir().to_string_lossy().into_owned();
    let export = fixture.run(&["export", "1", "--output", &output_dir_arg]);
    assert!(
        export.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&export.stderr)
    );
    assert!(String::from_utf8_lossy(&export.stdout).contains("导出完成"));
}

/// #14 doctor 环境预检：必须报告输出目录可写性与默认输出目录解析，
/// 让 AppKit / TUI / Skill 消费者在真正写文件前就能发现问题。
#[test]
fn doctor_json_reports_environment_preflight_beyond_the_databases() {
    let fixture = Fixture::new();
    let output = fixture.run(&["doctor", "--json"]);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON only");

    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["status"], "ok");

    let environment = &value["environment"];
    assert!(
        environment.is_object(),
        "doctor must report an environment preflight, not only databases: {value}"
    );
    assert_eq!(
        environment["home"]["status"], "ok",
        "an injected HOME must be reported as usable"
    );
    assert!(
        environment["home"]["path"]
            .as_str()
            .is_some_and(|p| !p.is_empty()),
        "the resolved HOME path must be reported"
    );
    // `~/books-exported` 在全新机器上并不存在，这不算故障：只要它可被创建，
    // doctor 就该报 `missing`（尚未导出）而不是 `unwritable`。
    let output_dir = &environment["default_output_dir"];
    assert_eq!(
        output_dir["status"], "missing",
        "a not-yet-created default output directory is a normal state: {value}"
    );
    assert_eq!(
        output_dir["writable"], true,
        "the parent must be writable so the directory can be created: {value}"
    );
    assert!(
        output_dir["path"]
            .as_str()
            .is_some_and(|p| p.ends_with("books-exported")),
        "the default output directory must be reported: {value}"
    );
    // 注意：`as_u64().is_some()` 对 0u64 也成立，会让"报告 0 字节"这种
    // 错误实现蒙混过关，所以必须断言真实容量 > 0。
    let free_bytes = environment["free_bytes"]
        .as_u64()
        .expect("doctor must report free bytes for the output volume");
    assert!(
        free_bytes > 0,
        "a fresh HOME has free space; reporting 0 would make consumers think the disk is full: {value}"
    );
}

/// 负向控制：默认输出目录不可写时，doctor 必须直说，不能报成可写。
#[cfg(unix)]
#[test]
fn doctor_json_reports_an_unwritable_default_output_directory() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::new();
    // 保留 Fixture 的数据库，只把默认输出目录本身变成不可写。
    let output_dir = fixture.home().join("books-exported");
    std::fs::create_dir_all(&output_dir).expect("output dir");
    std::fs::set_permissions(&output_dir, std::fs::Permissions::from_mode(0o500))
        .expect("chmod output dir");

    let output = fixture.run(&["doctor", "--json"]);

    // 恢复权限，避免 TempDir 清理失败。
    std::fs::set_permissions(&output_dir, std::fs::Permissions::from_mode(0o755))
        .expect("restore chmod");

    assert!(
        output.status.success(),
        "doctor must still succeed and report the problem: stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON only");
    let dir = &value["environment"]["default_output_dir"];
    assert_eq!(
        dir["status"], "unwritable",
        "a read-only output directory must be reported, not hidden: {value}"
    );
    assert_eq!(dir["writable"], false);
}

/// 一个本地 TCP 监听器，用来统计子进程是否尝试过任何出站连接。
struct ConnectionCounter {
    port: u16,
    connections: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl ConnectionCounter {
    fn start() -> Self {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind counter");
        let port = listener.local_addr().expect("addr").port();
        let connections = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));

        let accept_connections = Arc::clone(&connections);
        let accept_stop = Arc::clone(&stop);
        // 必须在 spawn 之前设为非阻塞：否则 Drop 先跑 join 时，
        // 线程内的 accept() 会永远阻塞，把测试套件挂死。
        listener.set_nonblocking(true).expect("nonblocking");
        let handle = std::thread::spawn(move || {
            while !accept_stop.load(std::sync::atomic::Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        accept_connections.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        drop(stream);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            port,
            connections,
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for ConnectionCounter {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Fixture {
    /// 在「任何出站连接都会被计数」的前提下运行一个命令。
    fn run_counting_connections(&self, counter: &ConnectionCounter, args: &[&str]) -> Output {
        let proxy = format!("http://127.0.0.1:{}", counter.port);
        Command::new(env!("CARGO_BIN_EXE_apple-books-exporter"))
            .args(args)
            .env("HOME", self.home.path())
            .env("http_proxy", &proxy)
            .env("HTTP_PROXY", &proxy)
            .env("https_proxy", &proxy)
            .env("HTTPS_PROXY", &proxy)
            .env("ALL_PROXY", &proxy)
            .env("all_proxy", &proxy)
            .output()
            .expect("run CLI")
    }
}

/// #14 Local Data Boundary：`list` / `annotations` / `export` 不得发起任何网络请求。
///
/// 之前的证据只是「阅读代码判断 provider 客户端不可达」，不是运行时证明。
/// 这里把全部代理指向一个会计数的本地监听器：任何出站连接尝试都会被记录，
/// 从而在运行时证明这三个只读命令确实离线。
#[test]
fn read_only_machine_commands_make_no_network_requests() {
    let fixture = Fixture::new();
    let counter = ConnectionCounter::start();

    let list = fixture.run_counting_connections(&counter, &["list", "--json"]);
    assert!(
        list.status.success(),
        "list --json must succeed: stderr={}",
        String::from_utf8_lossy(&list.stderr)
    );

    let asset_id: String = serde_json::from_slice::<Value>(&list.stdout)
        .expect("list JSON")
        .pointer("/books/0/asset_id")
        .and_then(Value::as_str)
        .expect("asset id")
        .to_string();

    let annotations = fixture.run_counting_connections(
        &counter,
        &["annotations", "--asset-id", &asset_id, "--json"],
    );
    assert!(
        annotations.status.success(),
        "annotations --json must succeed: stderr={}",
        String::from_utf8_lossy(&annotations.stderr)
    );

    let output_dir = fixture.output_dir().to_string_lossy().into_owned();
    let export = fixture.run_counting_connections(
        &counter,
        &[
            "export",
            "--asset-id",
            &asset_id,
            "--json",
            "--output",
            &output_dir,
        ],
    );
    assert!(
        export.status.success(),
        "export --json must succeed: stderr={}",
        String::from_utf8_lossy(&export.stderr)
    );

    assert_eq!(
        counter
            .connections
            .load(std::sync::atomic::Ordering::SeqCst),
        0,
        "list, annotations and export must not open any outbound connection"
    );
}

// ─────────────────────────────────────────────────────────────
// config 子命令：不该丢字段，也不该在没参数时写盘
//
// 回归的是两个独立缺陷：
//   1. save_config 用 to_string_pretty 序列化整个结构体，结构体没声明的键会在
//      写盘时静默消失。实测丢掉过 epub_mappings / context_chars /
//      filename_max_length / card_gen.image_api / max_highlight_len /
//      max_explanation_len 六项。
//   2. 四个参数全是可选的，所以「一个参数都不带给」的调用此前也会回写；
//      它读起来像只读命令。
// 3. --provider 此前被解析后丢弃（分发处写的是 `provider: _`）。
//
// 注意：CLI 的 --config 默认是相对路径，不读 HOME，所以本测试必须显式传
// --config 并把配置放在 fixture 自己的 home 下；否则会污染仓库的真配置。
// ─────────────────────────────────────────────────────────────

const CONFIG_WITH_UNKNOWN_KEYS: &str = r#"{
  "llm": {
    "provider": "openai_compatible",
    "base_url": "https://api.minimax.cn/v1",
    "api_key": "sk-secret-placeholder",
    "model": "MiniMax-M3",
    "batch_size": 5,
    "max_retries": 3,
    "retry_delays": [1000, 3000],
    "llm_only_unknown_key": "keep-me"
  },
  "api_configs": [
    { "name": "默认", "base_url": "https://x/v1", "api_key": "", "model": "m", "api_only_unknown_key": 7 }
  ],
  "card_gen": {
    "enrich_prompt": "p",
    "enrich_api": "",
    "image_api": "",
    "max_highlight_len": 500,
    "max_explanation_len": 1000
  },
  "epub_mappings": { "foo": "bar" },
  "output_format": "obsidian",
  "card_style": "dark",
  "card_output": "~/cards/",
  "context_chars": 200,
  "filename_max_length": 20
}"#;

/// 在 fixture 的 home 下放一份配置，路径对 CLI 显式可见。
fn stage_config(home: &Path) -> PathBuf {
    let path = home.join("knowledge_config.json");
    std::fs::write(&path, CONFIG_WITH_UNKNOWN_KEYS).expect("write config");
    path
}

fn read_value(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).expect("read config")).expect("config json")
}

/// 每条写盘路径都得保住未知键。
#[test]
fn config_subcommand_preserves_unknown_keys_on_every_write_path() {
    for (flag, value, expected_json_pointer) in [
        ("--base-url", "https://changed/v1", "/llm/base_url"),
        ("--model", "other-model", "/llm/model"),
        ("--api-key", "sk-new", "/llm/api_key"),
        ("--provider", "azure_compatible", "/llm/provider"),
    ] {
        let fixture = Fixture::new();
        let path = stage_config(fixture.home());

        let output = fixture.run(&["--config", path.to_str().unwrap(), "config", flag, value]);
        assert!(
            output.status.success(),
            "{flag} {value} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        let after = read_value(&path);

        // 顶层未知键
        for key in ["epub_mappings", "context_chars", "filename_max_length"] {
            assert!(
                after.get(key).is_some(),
                "{flag} dropped top-level key {key}"
            );
        }
        assert_eq!(after["epub_mappings"]["foo"], Value::from("bar"));
        assert_eq!(after["context_chars"], Value::from(200));

        // card_gen 的未知键
        for key in ["image_api", "max_highlight_len", "max_explanation_len"] {
            assert!(
                after["card_gen"].get(key).is_some(),
                "{flag} dropped card_gen.{key}"
            );
        }

        // 嵌套层的未知键
        assert_eq!(after["llm"]["llm_only_unknown_key"], Value::from("keep-me"));
        assert_eq!(
            after["api_configs"][0]["api_only_unknown_key"],
            Value::from(7)
        );

        // 真正要改的字段确实改了
        let mut p: &Value = &after;
        for seg in expected_json_pointer.trim_start_matches('/').split('/') {
            p = &p[seg];
        }
        assert_eq!(p, &Value::from(value), "{flag} did not apply the change");
    }
}

/// --provider 此前被解析出来就丢掉了（分发处写的是 `provider: _`），传了等于没传。
#[test]
fn config_provider_flag_actually_takes_effect() {
    let fixture = Fixture::new();
    let path = stage_config(fixture.home());

    let output = fixture.run(&[
        "--config",
        path.to_str().unwrap(),
        "config",
        "--provider",
        "azure_compatible",
    ]);
    assert!(output.status.success());

    assert_eq!(
        read_value(&path)["llm"]["provider"],
        Value::from("azure_compatible")
    );
}

/// 没有参数时是「看配置」，不是「改配置」：文件必须一个字节都不动。
#[test]
fn config_subcommand_without_flags_does_not_touch_the_file() {
    let fixture = Fixture::new();
    let path = stage_config(fixture.home());
    let before = std::fs::read(&path).expect("read before");
    let before_mtime = std::fs::metadata(&path).expect("stat before").modified();

    let output = fixture.run(&["--config", path.to_str().unwrap(), "config"]);
    assert!(output.status.success());

    let after = std::fs::read(&path).expect("read after");
    assert_eq!(before, after, "flagless `config` must not rewrite the file");
    assert_eq!(
        before_mtime.ok(),
        std::fs::metadata(&path)
            .expect("stat after")
            .modified()
            .ok(),
        "flagless `config` must not touch the file's mtime"
    );

    // 它仍要打印当前配置
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("MiniMax-M3"), "stdout: {stdout}");
    assert!(
        stdout.contains("Provider: openai_compatible"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("未提供任何选项"), "stdout: {stdout}");

    // 密钥不能落到输出里
    assert!(
        !stdout.contains("sk-secret-placeholder"),
        "the API key must never be echoed: {stdout}"
    );
}

/// 文件不存在时「看配置」也允许（load_config 回退默认），且不带参数不创建文件。
#[test]
fn flagless_config_on_a_missing_file_creates_nothing() {
    let fixture = Fixture::new();
    // 不调用 stage_config；让 --config 指向一个还没创建的路径
    let ghost = fixture.home().join("config/knowledge_config.json");
    assert!(!ghost.exists());

    let output = fixture.run(&["--config", ghost.to_str().unwrap(), "config"]);
    assert!(output.status.success());

    assert!(
        !ghost.exists(),
        "a read-only `config` invocation must not create a configuration file"
    );
}
