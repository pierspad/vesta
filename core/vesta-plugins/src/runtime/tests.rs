use super::*;
use crate::manifest::{PluginEntry, PluginPermissions};

static ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct EnvRestore(Vec<(&'static str, Option<std::ffi::OsString>)>);

impl Drop for EnvRestore {
    fn drop(&mut self) {
        for (key, prev) in self.0.drain(..).rev() {
            // SAFETY: tests holding ENV_LOCK serialize all process env mutations.
            unsafe {
                match prev {
                    Some(val) => std::env::set_var(key, val),
                    None => std::env::remove_var(key),
                }
            }
        }
    }
}

fn python_manifest(id: &str, script: &str, scopes: Vec<&str>) -> PluginManifest {
    PluginManifest {
        id: id.to_string(),
        name: format!("Test {id}"),
        version: "1.0.0".to_string(),
        api_version: 1,
        extensions: vec![],
        description: None,
        long_description: None,
        readme: None,
        icon: None,
        author: None,
        homepage: None,
        repository: None,
        entry: PluginEntry {
            command: vec![
                "python3".to_string(),
                "-u".to_string(),
                "-c".to_string(),
                script.to_string(),
            ],
            os: None,
        },
        permissions: PluginPermissions {
            scopes: scopes.into_iter().map(str::to_string).collect(),
        },
        tab: None,
        settings: None,
    }
}

#[tokio::test]
async fn env_isolation_strips_parent_secrets_and_passes_scopes() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = PluginRuntimeManager::new();

    let script = r#"
import json, os, sys
init_params = {}
for line in sys.stdin:
    req = json.loads(line)
    m = req.get("method")
    if m == "initialize":
        init_params = req.get("params", {})
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": {"ok": True}}), flush=True)
    elif m == "render":
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": {"env": dict(os.environ), "init": init_params}}), flush=True)
    elif m == "shutdown":
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": None}), flush=True)
        break
"#;

    // Pure env-allowlist & proxy-gating check (avoids mutating global HTTP_PROXY during parallel tests).
    let synthetic_parent: HashMap<&str, &str> = HashMap::from([
        ("PATH", "/usr/bin"),
        ("VESTA_TEST_SECRET", "top-secret"),
        ("OPENAI_API_KEY", "sk-test"),
        ("HTTP_PROXY", "http://127.0.0.1:9999"),
        ("HTTPS_PROXY", "http://127.0.0.1:9999"),
        ("REQUESTS_CA_BUNDLE", "/tmp/ca.pem"),
    ]);
    let dl_env_map: HashMap<String, String> = build_plugin_env(
        "env-dl",
        dir.path(),
        &["filesystem:downloads".to_string()],
        Some(&dir.path().join("downloads")),
        |k| synthetic_parent.get(k).map(std::ffi::OsString::from),
    )
    .into_iter()
    .map(|(k, v)| {
        (
            k.to_string_lossy().into_owned(),
            v.to_string_lossy().into_owned(),
        )
    })
    .collect();
    assert_eq!(dl_env_map.get("PATH").map(String::as_str), Some("/usr/bin"));
    assert!(!dl_env_map.contains_key("VESTA_TEST_SECRET"));
    assert!(!dl_env_map.contains_key("OPENAI_API_KEY"));
    assert!(!dl_env_map.contains_key("HTTP_PROXY"));
    assert!(!dl_env_map.contains_key("HTTPS_PROXY"));
    assert!(!dl_env_map.contains_key("REQUESTS_CA_BUNDLE"));
    assert!(dl_env_map.contains_key("VESTA_DOWNLOADS_DIR"));

    let net_env_map: HashMap<String, String> =
        build_plugin_env("env-net", dir.path(), &["network".to_string()], None, |k| {
            synthetic_parent.get(k).map(std::ffi::OsString::from)
        })
        .into_iter()
        .map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.to_string_lossy().into_owned(),
            )
        })
        .collect();
    assert_eq!(
        net_env_map.get("HTTP_PROXY").map(String::as_str),
        Some("http://127.0.0.1:9999")
    );
    assert_eq!(
        net_env_map.get("HTTPS_PROXY").map(String::as_str),
        Some("http://127.0.0.1:9999")
    );
    assert_eq!(
        net_env_map.get("REQUESTS_CA_BUNDLE").map(String::as_str),
        Some("/tmp/ca.pem")
    );
    assert!(!net_env_map.contains_key("VESTA_TEST_SECRET"));
    assert!(!net_env_map.contains_key("OPENAI_API_KEY"));
    assert!(!net_env_map.contains_key("VESTA_DOWNLOADS_DIR"));

    let (downloads_res, network_res, bad_scope_err, empty_scope_err) = {
        let _lock = ENV_LOCK.lock().await;
        let _restore = EnvRestore(vec![(
            "VESTA_SANDBOX_TEST_SECRET",
            std::env::var_os("VESTA_SANDBOX_TEST_SECRET"),
        )]);
        // SAFETY: serialized under ENV_LOCK; key is private to this test.
        unsafe {
            std::env::set_var("VESTA_SANDBOX_TEST_SECRET", "top-secret");
        }

        let manifest_dl = python_manifest("env-dl", script, vec!["filesystem:downloads"]);
        let proc_dl = runtime
            .ensure_running(&manifest_dl, dir.path(), None, "en", &HashMap::new(), false)
            .await
            .unwrap();
        let dl_val = runtime
            .render(&proc_dl, "main", serde_json::json!({}), "en", false)
            .await
            .unwrap();
        runtime.stop_plugin("env-dl").await;

        let manifest_net = python_manifest("env-net", script, vec!["network"]);
        let proc_net = runtime
            .ensure_running(
                &manifest_net,
                dir.path(),
                None,
                "en",
                &HashMap::new(),
                false,
            )
            .await
            .unwrap();
        let net_val = runtime
            .render(&proc_net, "main", serde_json::json!({}), "en", false)
            .await
            .unwrap();
        runtime.stop_plugin("env-net").await;

        let bad_manifest = python_manifest("env-bad", script, vec!["shell:exec"]);
        let bad_err = runtime
            .ensure_running(
                &bad_manifest,
                dir.path(),
                None,
                "en",
                &HashMap::new(),
                false,
            )
            .await;
        let empty_manifest = python_manifest("env-empty", script, vec!["  "]);
        let empty_err = runtime
            .ensure_running(
                &empty_manifest,
                dir.path(),
                None,
                "en",
                &HashMap::new(),
                false,
            )
            .await;

        (dl_val, net_val, bad_err, empty_err)
    };

    assert!(bad_scope_err.is_err());
    assert!(empty_scope_err.is_err());

    let dl_env = downloads_res["env"].as_object().unwrap();
    assert_eq!(dl_env["VESTA_PLUGIN_ID"], "env-dl");
    assert_eq!(dl_env["VESTA_API_VERSION"], "1");
    assert!(dl_env.contains_key("VESTA_DATA_DIR"));
    assert_eq!(dl_env["VESTA_PLUGIN_SCOPES"], "filesystem:downloads");
    assert!(dl_env.contains_key("VESTA_DOWNLOADS_DIR"));
    assert!(!dl_env.contains_key("VESTA_SANDBOX_TEST_SECRET"));
    assert_eq!(
        downloads_res["init"]["permissions"]["scopes"],
        serde_json::json!(["filesystem:downloads"])
    );
    assert!(downloads_res["init"]["permissions"]["downloadsDir"].is_string());
    assert_eq!(
        downloads_res["init"]["host"]["vestaVersion"],
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(
        downloads_res["init"]["host"]["platform"],
        std::env::consts::OS
    );
    assert_eq!(
        downloads_res["init"]["host"]["capabilities"],
        serde_json::json!([
            "footer",
            "card",
            "pagination",
            "mediaPlayer",
            "pathPreviewModal",
            "pathClearable",
            "settingsReload"
        ])
    );

    let net_env = network_res["env"].as_object().unwrap();
    assert_eq!(net_env["VESTA_PLUGIN_SCOPES"], "network");
    assert!(!net_env.contains_key("VESTA_DOWNLOADS_DIR"));
    assert!(!net_env.contains_key("VESTA_SANDBOX_TEST_SECRET"));
    assert!(
        network_res["init"]["permissions"]
            .get("downloadsDir")
            .is_none()
    );
}

#[tokio::test]
async fn bounded_stdout_rejects_oversized_rpc_line_without_oom() {
    let oversized = vec![b'a'; MAX_PLUGIN_RPC_LINE_BYTES + 1024];
    let mut reader = BufReader::new(std::io::Cursor::new(oversized));
    let err = read_bounded_rpc_line(&mut reader, MAX_PLUGIN_RPC_LINE_BYTES)
        .await
        .unwrap_err();
    assert!(err.contains("exceeded"));

    let dir = tempfile::tempdir().unwrap();
    let runtime = PluginRuntimeManager::new();
    let script = format!(
        r#"
import json, sys
for line in sys.stdin:
    req = json.loads(line)
    m = req.get("method")
    if m == "initialize":
        print(json.dumps({{"jsonrpc": "2.0", "id": req["id"], "result": {{"ok": True}}}}), flush=True)
    elif m == "render":
        sys.stdout.write("a" * ({limit} + 4096) + "\n")
        sys.stdout.flush()
    elif m == "shutdown":
        break
"#,
        limit = MAX_PLUGIN_RPC_LINE_BYTES
    );
    let manifest = python_manifest("big-stdout", &script, vec![]);
    let proc = runtime
        .ensure_running(&manifest, dir.path(), None, "en", &HashMap::new(), false)
        .await
        .unwrap();
    let render_res = tokio::time::timeout(
        Duration::from_secs(5),
        runtime.render(&proc, "main", serde_json::json!({}), "en", false),
    )
    .await
    .expect("render must fail promptly instead of waiting 15s");
    assert!(render_res.is_err());
    runtime.stop_plugin("big-stdout").await;
}

#[tokio::test]
async fn bounded_stderr_handles_oversized_line_without_oom() {
    let (mut writer, reader) = tokio::io::duplex(16 * 1024);
    let write_task = tokio::spawn(async move {
        let chunk = vec![b'x'; 64 * 1024];
        for _ in 0..16 {
            writer.write_all(&chunk).await.unwrap();
        }
        writer.write_all(b"\nnext line\n").await.unwrap();
        writer.shutdown().await.unwrap();
    });
    let mut buf_reader = BufReader::new(reader);
    let (first, truncated) =
        read_bounded_stderr_line(&mut buf_reader, MAX_PLUGIN_STDERR_LINE_BYTES)
            .await
            .unwrap()
            .unwrap();
    assert!(truncated);
    assert_eq!(first.len(), MAX_PLUGIN_STDERR_LINE_BYTES);
    let (second, truncated_second) =
        read_bounded_stderr_line(&mut buf_reader, MAX_PLUGIN_STDERR_LINE_BYTES)
            .await
            .unwrap()
            .unwrap();
    assert!(!truncated_second);
    assert_eq!(second, "next line");
    assert!(
        read_bounded_stderr_line(&mut buf_reader, MAX_PLUGIN_STDERR_LINE_BYTES)
            .await
            .unwrap()
            .is_none()
    );
    write_task.await.unwrap();

    let dir = tempfile::tempdir().unwrap();
    let runtime = PluginRuntimeManager::new();
    let script = r#"
import json, sys
for line in sys.stdin:
    req = json.loads(line)
    m = req.get("method")
    if m == "initialize":
        sys.stderr.write("e" * (512 * 1024) + "\n")
        sys.stderr.flush()
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": {"ok": True}}), flush=True)
    elif m == "render":
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": {"status": "ok"}}), flush=True)
    elif m == "shutdown":
        break
"#;
    let manifest = python_manifest("big-stderr", script, vec![]);
    let proc = runtime
        .ensure_running(&manifest, dir.path(), None, "en", &HashMap::new(), false)
        .await
        .unwrap();
    let rendered = runtime
        .render(&proc, "main", serde_json::json!({}), "en", false)
        .await
        .unwrap();
    assert_eq!(rendered["status"], "ok");
    runtime.stop_plugin("big-stderr").await;
}

#[tokio::test]
async fn is_alive_returns_false_after_subprocess_exits_and_respawns() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = PluginRuntimeManager::new();
    let script = r#"
import json, os, sys
for line in sys.stdin:
    req = json.loads(line)
    m = req.get("method")
    if m == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": {"pid": os.getpid()}}), flush=True)
    elif m == "render":
        params = req.get("params", {}).get("params", {})
        if params.get("die"):
            sys.exit(0)
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": {"pid": os.getpid()}}), flush=True)
    elif m == "shutdown":
        break
"#;
    let manifest = python_manifest("respawn-plugin", script, vec![]);
    let proc1 = runtime
        .ensure_running(&manifest, dir.path(), None, "en", &HashMap::new(), false)
        .await
        .unwrap();
    let r1 = runtime
        .render(&proc1, "main", serde_json::json!({}), "en", false)
        .await
        .unwrap();
    assert!(proc1.is_alive());

    let _ = runtime
        .render(
            &proc1,
            "main",
            serde_json::json!({"die": true}),
            "en",
            false,
        )
        .await;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while proc1.is_alive() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!proc1.is_alive());

    let proc2 = runtime
        .ensure_running(&manifest, dir.path(), None, "en", &HashMap::new(), false)
        .await
        .unwrap();
    assert!(!Arc::ptr_eq(&proc1, &proc2));
    assert!(proc2.is_alive());
    let r2 = runtime
        .render(&proc2, "main", serde_json::json!({}), "en", false)
        .await
        .unwrap();
    assert_ne!(r1["pid"], r2["pid"]);
    runtime.stop_plugin("respawn-plugin").await;
}

#[tokio::test]
async fn initialize_failure_kills_child_and_does_not_cache_broken_process() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = PluginRuntimeManager::new();

    // Subcase A: immediate exit / RPC error on initialize
    let fail_script = r#"
import json, sys
line = sys.stdin.readline()
req = json.loads(line)
print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "error": {"code": -32000, "message": "init boom"}}), flush=True)
sys.exit(1)
"#;
    let fail_manifest = python_manifest("init-error", fail_script, vec![]);
    let err = runtime
        .ensure_running(
            &fail_manifest,
            dir.path(),
            None,
            "en",
            &HashMap::new(),
            false,
        )
        .await;
    assert!(err.is_err());
    assert!(!runtime.processes.lock().await.contains_key("init-error"));

    // Subcase B: timeout on initialize kills and reaps child
    let pid_file = dir.path().join("slow.pid");
    let sleep_script = format!(
        r#"
import os, time
with open({pid_path:?}, "w") as f:
    f.write(str(os.getpid()))
time.sleep(5)
"#,
        pid_path = pid_file.to_string_lossy()
    );
    let timeout_manifest = python_manifest("init-timeout", &sleep_script, vec![]);
    let timeout_err = runtime
        .ensure_running_with_init_timeout(
            &timeout_manifest,
            dir.path(),
            None,
            "en",
            &HashMap::new(),
            false,
            Duration::from_millis(200),
        )
        .await;
    assert!(timeout_err.is_err());
    assert!(!runtime.processes.lock().await.contains_key("init-timeout"));

    if let Ok(pid_text) = std::fs::read_to_string(&pid_file)
        && let Ok(pid) = pid_text.trim().parse::<u32>()
    {
        #[cfg(target_os = "linux")]
        assert!(
            !Path::new(&format!("/proc/{pid}")).exists(),
            "timed out plugin pid {pid} must be killed and reaped"
        );
    }
}

#[tokio::test]
async fn processes_lock_is_not_held_during_slow_initialize() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Arc::new(PluginRuntimeManager::new());

    let slow_script = r#"
import json, sys, time
for line in sys.stdin:
    req = json.loads(line)
    m = req.get("method")
    if m == "initialize":
        time.sleep(0.45)
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": {"ok": True}}), flush=True)
    elif m == "shutdown":
        break
"#;
    let fast_script = r#"
import json, sys
for line in sys.stdin:
    req = json.loads(line)
    m = req.get("method")
    if m == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": {"ok": True}}), flush=True)
    elif m == "shutdown":
        break
"#;

    let slow_manifest = python_manifest("slow-plugin", slow_script, vec![]);
    let fast_manifest = python_manifest("fast-plugin", fast_script, vec![]);

    let slow_done = Arc::new(AtomicBool::new(false));
    let slow_done_clone = slow_done.clone();
    let runtime_slow = runtime.clone();
    let dir_slow = dir.path().to_path_buf();
    let slow_task = tokio::spawn(async move {
        let res = runtime_slow
            .ensure_running(
                &slow_manifest,
                &dir_slow,
                None,
                "en",
                &HashMap::new(),
                false,
            )
            .await;
        slow_done_clone.store(true, Ordering::SeqCst);
        res
    });

    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(
        runtime.processes.try_lock().is_ok(),
        "processes mutex must not be held during slow initialize"
    );

    let fast_start = tokio::time::Instant::now();
    let fast_proc = runtime
        .ensure_running(
            &fast_manifest,
            dir.path(),
            None,
            "en",
            &HashMap::new(),
            false,
        )
        .await
        .unwrap();
    let fast_elapsed = fast_start.elapsed();
    assert!(fast_proc.is_alive());
    assert!(
        fast_elapsed < Duration::from_millis(300),
        "fast plugin took too long ({fast_elapsed:?}); slow init blocked it"
    );
    assert!(
        !slow_done.load(Ordering::SeqCst),
        "fast plugin should finish before slow plugin completes initialize"
    );

    let slow_proc = slow_task.await.unwrap().unwrap();
    assert!(slow_proc.is_alive());

    // Concurrent ensure_running for the same slow plugin ID spawns only once
    let count_file = dir.path().join("spawns.txt");
    let dedup_script = format!(
        r#"
import json, os, sys, time
with open({count_path:?}, "a") as f:
    f.write(str(os.getpid()) + "\n")
for line in sys.stdin:
    req = json.loads(line)
    m = req.get("method")
    if m == "initialize":
        time.sleep(0.25)
        print(json.dumps({{"jsonrpc": "2.0", "id": req["id"], "result": {{"ok": True}}}}), flush=True)
    elif m == "shutdown":
        break
"#,
        count_path = count_file.to_string_lossy()
    );
    let dedup_manifest = python_manifest("dedup-plugin", &dedup_script, vec![]);
    let empty_settings = HashMap::new();
    let (r1, r2) = tokio::join!(
        runtime.ensure_running(
            &dedup_manifest,
            dir.path(),
            None,
            "en",
            &empty_settings,
            false
        ),
        runtime.ensure_running(
            &dedup_manifest,
            dir.path(),
            None,
            "en",
            &empty_settings,
            false
        )
    );
    let p1 = r1.unwrap();
    let p2 = r2.unwrap();
    assert!(Arc::ptr_eq(&p1, &p2));
    let spawns = std::fs::read_to_string(&count_file).unwrap();
    assert_eq!(spawns.lines().count(), 1);

    runtime.stop_plugin("fast-plugin").await;
    runtime.stop_plugin("slow-plugin").await;
    runtime.stop_plugin("dedup-plugin").await;
}

#[tokio::test]
async fn stop_plugin_wakes_slow_initialize_immediately_via_stop_notify() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Arc::new(PluginRuntimeManager::new());

    let pid_file = dir.path().join("notify.pid");
    let ready_file = dir.path().join("notify.ready");
    let script = format!(
        r#"
import json, os, sys, time
with open({pid_path:?}, "w") as f:
    f.write(str(os.getpid()))
    f.flush()
for line in sys.stdin:
    req = json.loads(line)
    if req.get("method") == "initialize":
        with open({ready_path:?}, "w") as f:
            f.write("ready")
            f.flush()
        time.sleep(10)
        break
"#,
        pid_path = pid_file.to_string_lossy(),
        ready_path = ready_file.to_string_lossy(),
    );
    let manifest = python_manifest("stop-notify-immediate", &script, vec![]);

    let runtime_init = runtime.clone();
    let dir_init = dir.path().to_path_buf();
    let start = tokio::time::Instant::now();
    let init_task = tokio::spawn(async move {
        runtime_init
            .ensure_running_with_init_timeout(
                &manifest,
                &dir_init,
                None,
                "en",
                &HashMap::new(),
                false,
                Duration::from_secs(10),
            )
            .await
    });

    let wait_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !ready_file.exists() && tokio::time::Instant::now() < wait_deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(ready_file.exists(), "plugin must reach initialize");

    runtime.stop_plugin("stop-notify-immediate").await;
    let init_res = tokio::time::timeout(Duration::from_secs(3), init_task)
        .await
        .expect("stop_plugin must wake initialize immediately instead of waiting 10s")
        .unwrap();
    let elapsed = start.elapsed();

    assert!(init_res.is_err());
    assert!(
        elapsed < Duration::from_secs(3),
        "stop_notify wakeup took too long: {elapsed:?}"
    );
    assert!(
        !runtime
            .processes
            .lock()
            .await
            .contains_key("stop-notify-immediate")
    );

    let pid: u32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    #[cfg(target_os = "linux")]
    assert!(
        !Path::new(&format!("/proc/{pid}")).exists(),
        "cancelled plugin pid {pid} must be killed and reaped"
    );
}

#[tokio::test]
async fn stop_plugin_cancelling_as_initialize_finishes_does_not_insert_or_leak() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Arc::new(PluginRuntimeManager::new());

    let pid_file = dir.path().join("boundary.pid");
    let ready_file = dir.path().join("boundary.ready");
    let go_file = dir.path().join("boundary.go");
    let script = format!(
        r#"
import json, os, sys, time
with open({pid_path:?}, "w") as f:
    f.write(str(os.getpid()))
    f.flush()
for line in sys.stdin:
    req = json.loads(line)
    m = req.get("method")
    if m == "initialize":
        with open({ready_path:?}, "w") as f:
            f.write("ready")
            f.flush()
        while not os.path.exists({go_path:?}):
            time.sleep(0.005)
        print(json.dumps({{"jsonrpc": "2.0", "id": req["id"], "result": {{"ok": True}}}}), flush=True)
    elif m == "shutdown":
        print(json.dumps({{"jsonrpc": "2.0", "id": req["id"], "result": None}}), flush=True)
        break
"#,
        pid_path = pid_file.to_string_lossy(),
        ready_path = ready_file.to_string_lossy(),
        go_path = go_file.to_string_lossy(),
    );
    let manifest = python_manifest("stop-at-init-boundary", &script, vec![]);

    let runtime_init = runtime.clone();
    let dir_init = dir.path().to_path_buf();
    let manifest_init = manifest.clone();
    let init_task = tokio::spawn(async move {
        runtime_init
            .ensure_running_with_init_timeout(
                &manifest_init,
                &dir_init,
                None,
                "en",
                &HashMap::new(),
                false,
                Duration::from_secs(5),
            )
            .await
    });

    let wait_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !ready_file.exists() && tokio::time::Instant::now() < wait_deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(ready_file.exists(), "plugin must reach initialize");

    // Hold `processes` lock so `ensure_running` completes `initialize` and parks right on
    // `self.processes.lock().await` while `stop_plugin` increments `slot.generation`.
    let procs_guard = runtime.processes.lock().await;
    std::fs::write(&go_file, "go").unwrap();
    tokio::time::sleep(Duration::from_millis(60)).await;

    let runtime_stop = runtime.clone();
    let stop_task = tokio::spawn(async move {
        runtime_stop.stop_plugin("stop-at-init-boundary").await;
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    drop(procs_guard);

    let (init_res, stop_res) = tokio::join!(init_task, stop_task);
    stop_res.unwrap();
    let err = match init_res.unwrap() {
        Ok(_) => {
            panic!("ensure_running must not succeed after stop_plugin incremented generation")
        }
        Err(err) => err,
    };
    assert!(
        err.contains("stopped during initialization") || err.contains("cancelled by stop_plugin"),
        "unexpected error message: {err}"
    );
    assert!(
        !runtime
            .processes
            .lock()
            .await
            .contains_key("stop-at-init-boundary"),
        "stopped plugin must never be inserted into processes"
    );

    let pid: u32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    #[cfg(target_os = "linux")]
    assert!(
        !Path::new(&format!("/proc/{pid}")).exists(),
        "stopped plugin pid {pid} must be killed and reaped"
    );

    // Concurrent race without holding `processes`: plugin must never remain cached or alive.
    let _ = std::fs::remove_file(&ready_file);
    let _ = std::fs::remove_file(&go_file);
    let _ = std::fs::remove_file(&pid_file);

    let runtime_init2 = runtime.clone();
    let dir_init2 = dir.path().to_path_buf();
    let init_task2 = tokio::spawn(async move {
        runtime_init2
            .ensure_running_with_init_timeout(
                &manifest,
                &dir_init2,
                None,
                "en",
                &HashMap::new(),
                false,
                Duration::from_secs(5),
            )
            .await
    });

    let wait_deadline2 = tokio::time::Instant::now() + Duration::from_secs(5);
    while !ready_file.exists() && tokio::time::Instant::now() < wait_deadline2 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(ready_file.exists(), "plugin must reach initialize on retry");

    std::fs::write(&go_file, "go").unwrap();
    let runtime_stop2 = runtime.clone();
    let (_, _) = tokio::join!(
        init_task2,
        runtime_stop2.stop_plugin("stop-at-init-boundary")
    );

    assert!(
        !runtime
            .processes
            .lock()
            .await
            .contains_key("stop-at-init-boundary"),
        "concurrently stopped plugin must not remain in processes"
    );
    let pid2: u32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    #[cfg(target_os = "linux")]
    assert!(
        !Path::new(&format!("/proc/{pid2}")).exists(),
        "concurrently stopped plugin pid {pid2} must be killed and reaped"
    );
}

#[test]
fn vesta_cli_scope_validation_and_executable_resolution() {
    let scopes = normalize_plugin_scopes(
        "cli-plugin",
        &[
            "network".to_string(),
            "VESTA:CLI".to_string(),
            "vesta:cli".to_string(),
        ],
    )
    .unwrap();
    assert_eq!(scopes, vec!["network", "vesta:cli"]);

    for &cmd in ALLOWED_PLUGIN_CLI_COMMANDS {
        let (parsed_cmd, parsed_args, parsed_timeout) =
            validate_plugin_cli_request(&serde_json::json!({
                "command": cmd,
                "args": ["--help"],
            }))
            .unwrap();
        assert_eq!(parsed_cmd, cmd);
        assert_eq!(parsed_args, vec!["--help"]);
        assert_eq!(
            parsed_timeout,
            Duration::from_secs(DEFAULT_PLUGIN_CLI_TIMEOUT_SECS)
        );
    }

    // Clamps timeoutSecs to [1, 1800]
    let (_, _, t_low) = validate_plugin_cli_request(&serde_json::json!({
        "command": "extract",
        "timeoutSecs": 0,
    }))
    .unwrap();
    assert_eq!(t_low, Duration::from_secs(MIN_PLUGIN_CLI_TIMEOUT_SECS));

    let (_, _, t_high) = validate_plugin_cli_request(&serde_json::json!({
        "command": "extract",
        "timeoutSecs": 99999,
    }))
    .unwrap();
    assert_eq!(t_high, Duration::from_secs(MAX_PLUGIN_CLI_TIMEOUT_SECS));

    // Rejects mcp, unknown commands, non-string args, and NUL bytes
    assert!(
        validate_plugin_cli_request(&serde_json::json!({"command": "mcp"})).is_err(),
        "mcp command must be rejected to prevent recursive MCP servers"
    );
    assert!(validate_plugin_cli_request(&serde_json::json!({"command": "shell"})).is_err());
    assert!(validate_plugin_cli_request(&serde_json::json!({"command": ""})).is_err());
    assert!(
        validate_plugin_cli_request(&serde_json::json!({
            "command": "extract",
            "args": [123],
        }))
        .is_err()
    );
    assert!(
        validate_plugin_cli_request(&serde_json::json!({
            "command": "extract",
            "args": ["bad\0arg"],
        }))
        .is_err()
    );

    // Executable resolution: sibling vesta-cli > exact vesta binary > PATH
    let dir = tempfile::tempdir().unwrap();
    let bin_dir = dir.path().join("bin");
    let path_dir = dir.path().join("path");
    std::fs::create_dir_all(&bin_dir).unwrap();
    std::fs::create_dir_all(&path_dir).unwrap();

    let cli_name = if cfg!(windows) {
        "vesta-cli.exe"
    } else {
        "vesta-cli"
    };
    let app_name = if cfg!(windows) { "vesta.exe" } else { "vesta" };
    let test_runner_bin = bin_dir.join("vesta-987654321");
    let app_bin = bin_dir.join(app_name);
    let sibling_cli = bin_dir.join(cli_name);
    let path_cli = path_dir.join(cli_name);

    std::fs::write(&test_runner_bin, "runner").unwrap();
    std::fs::write(&path_cli, "path-cli").unwrap();

    // Cargo test binary name (`vesta-<hash>`) is skipped in favor of PATH `vesta-cli`
    let resolved_from_test =
        resolve_plugin_cli_executable_from(Some(&test_runner_bin), Some(path_dir.as_os_str()));
    assert_eq!(resolved_from_test.as_deref(), Some(path_cli.as_path()));

    // Exact `vesta` binary is used when sibling `vesta-cli` is absent
    std::fs::write(&app_bin, "app").unwrap();
    let resolved_from_app =
        resolve_plugin_cli_executable_from(Some(&app_bin), Some(path_dir.as_os_str()));
    assert_eq!(resolved_from_app.as_deref(), Some(app_bin.as_path()));

    // Sibling `vesta-cli` takes precedence over `vesta`
    std::fs::write(&sibling_cli, "sibling-cli").unwrap();
    let resolved_sibling =
        resolve_plugin_cli_executable_from(Some(&app_bin), Some(path_dir.as_os_str()));
    assert_eq!(resolved_sibling.as_deref(), Some(sibling_cli.as_path()));
}

#[cfg(unix)]
#[tokio::test]
async fn vesta_cli_rpc_enforces_permission_and_executes_command_non_blocking() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let mock_cli = dir.path().join("mock-vesta-cli");
    let mock_cli_script = r#"#!/usr/bin/env python3
import json, os, sys
op = sys.argv[1] if len(sys.argv) > 1 else ""
args = sys.argv[2:]
if "--fail" in args:
    sys.stderr.write("simulated cli failure\n")
    sys.exit(2)
print(json.dumps({
    "op": op,
    "args": args,
    "invokedBy": os.environ.get("VESTA_INVOKED_BY_PLUGIN", ""),
}))
"#;
    std::fs::write(&mock_cli, mock_cli_script).unwrap();
    std::fs::set_permissions(&mock_cli, std::fs::Permissions::from_mode(0o755)).unwrap();

    let runtime = PluginRuntimeManager::new_with_cli_binary(mock_cli);

    let plugin_script = r#"
import json, sys

req_seq = 500

def call_host(method, params):
    global req_seq
    req_seq += 1
    rid = req_seq
    print(json.dumps({"jsonrpc": "2.0", "id": rid, "method": method, "params": params}), flush=True)
    while True:
        line = sys.stdin.readline()
        if not line:
            return {"eof": True}
        msg = json.loads(line)
        if msg.get("id") == rid and "method" not in msg:
            return msg

for line in sys.stdin:
    req = json.loads(line)
    m = req.get("method")
    if m == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": {"ok": True}}), flush=True)
    elif m == "render":
        p = req.get("params", {}).get("params", {})
        method = p.get("hostMethod", "vesta.cli")
        resp = call_host(method, p.get("cliParams", {}))
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": resp}), flush=True)
    elif m == "shutdown":
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": None}), flush=True)
        break
"#;

    // 1. Plugin WITHOUT `vesta:cli` permission scope is denied with -32003
    let unpriv_manifest = python_manifest("no-cli-scope", plugin_script, vec![]);
    let unpriv_proc = runtime
        .ensure_running(
            &unpriv_manifest,
            dir.path(),
            None,
            "en",
            &HashMap::new(),
            false,
        )
        .await
        .unwrap();
    let denied_res = runtime
        .render(
            &unpriv_proc,
            "main",
            serde_json::json!({
                "cliParams": {"command": "extract", "args": ["--help"]}
            }),
            "en",
            false,
        )
        .await
        .unwrap();
    assert_eq!(denied_res["error"]["code"], -32003);
    assert!(
        denied_res["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("vesta:cli")
    );
    runtime.stop_plugin("no-cli-scope").await;

    // 2. Plugin WITH `vesta:cli` scope executes allowed operations and rejects `mcp` / unknown methods
    let priv_manifest = python_manifest("with-cli-scope", plugin_script, vec!["vesta:cli"]);
    let priv_proc = runtime
        .ensure_running(
            &priv_manifest,
            dir.path(),
            None,
            "en",
            &HashMap::new(),
            false,
        )
        .await
        .unwrap();

    let ok_res = runtime
        .render(
            &priv_proc,
            "main",
            serde_json::json!({
                "cliParams": {
                    "command": "flashcards",
                    "args": ["preview", "--srt", "/tmp/demo.srt", "--json"]
                }
            }),
            "en",
            false,
        )
        .await
        .unwrap();
    assert_eq!(ok_res["result"]["ok"], true);
    assert_eq!(ok_res["result"]["exitCode"], 0);
    assert_eq!(ok_res["result"]["truncated"], false);
    let parsed_stdout: serde_json::Value =
        serde_json::from_str(ok_res["result"]["stdout"].as_str().unwrap()).unwrap();
    assert_eq!(parsed_stdout["op"], "flashcards");
    assert_eq!(
        parsed_stdout["args"],
        serde_json::json!(["preview", "--srt", "/tmp/demo.srt", "--json"])
    );
    assert_eq!(parsed_stdout["invokedBy"], "with-cli-scope");

    // Non-zero exit code is returned cleanly in result
    let fail_res = runtime
        .render(
            &priv_proc,
            "main",
            serde_json::json!({
                "cliParams": {
                    "command": "refine",
                    "args": ["--fail"]
                }
            }),
            "en",
            false,
        )
        .await
        .unwrap();
    assert_eq!(fail_res["result"]["ok"], false);
    assert_eq!(fail_res["result"]["exitCode"], 2);
    assert!(
        fail_res["result"]["stderr"]
            .as_str()
            .unwrap_or("")
            .contains("simulated cli failure")
    );

    // Disallowed command `mcp` is rejected with -32602
    let mcp_res = runtime
        .render(
            &priv_proc,
            "main",
            serde_json::json!({
                "cliParams": {"command": "mcp"}
            }),
            "en",
            false,
        )
        .await
        .unwrap();
    assert_eq!(mcp_res["error"]["code"], -32602);

    // Unknown host RPC method returns -32601 instead of hanging
    let unknown_res = runtime
        .render(
            &priv_proc,
            "main",
            serde_json::json!({
                "hostMethod": "vesta.unknownMethod",
                "cliParams": {}
            }),
            "en",
            false,
        )
        .await
        .unwrap();
    assert_eq!(unknown_res["error"]["code"], -32601);

    runtime.stop_plugin("with-cli-scope").await;
}

#[test]
fn vesta_cli_rejects_forbidden_flags_and_strips_secret_env() {
    let forbidden_cases = [
        ("extract", vec!["--ffmpeg", "/tmp/evil"]),
        ("extract", vec!["--FFMPEG=/tmp/evil"]),
        ("extract", vec!["--ffprobe", "/tmp/evil"]),
        ("extract", vec!["--ffprobe=/tmp/evil"]),
        ("translate", vec!["--config", "/etc/secret.toml"]),
        ("translate", vec!["--Config=/etc/secret.toml"]),
        ("translate", vec!["-c", "/etc/secret.toml"]),
        ("translate", vec!["-c=/etc/secret.toml"]),
        ("transcribe", vec!["--provider-config", "/tmp/p.json"]),
        ("transcribe", vec!["--provider-config=/tmp/p.json"]),
        ("transcribe", vec!["--api-key", "sk-secret"]),
        ("transcribe", vec!["--api-key=sk-secret"]),
        ("transcribe", vec!["--api-url", "http://169.254.169.254"]),
        ("refine", vec!["--API-URL=http://169.254.169.254"]),
    ];
    for (command, args) in forbidden_cases {
        let err = validate_plugin_cli_request(&serde_json::json!({
            "command": command,
            "args": args,
        }))
        .unwrap_err();
        assert!(
            err.contains("forbidden"),
            "expected forbidden flag error for {command} {args:?}, got: {err}"
        );
    }

    // `-c` is only blocked for `translate`, not unrelated commands if they had `-c`
    assert!(
        validate_plugin_cli_request(&serde_json::json!({
            "command": "translate",
            "args": ["-i", "in.srt", "-l", "es", "-o", "out.srt"],
        }))
        .is_ok()
    );

    let fake_parent: HashMap<&str, &str> = HashMap::from([
        ("PATH", "/usr/bin"),
        ("HOME", "/home/user"),
        ("OPENAI_API_KEY", "sk-secret"),
        ("GEMINI_API_KEY", "gem-secret"),
        ("AWS_SECRET_ACCESS_KEY", "aws-secret"),
    ]);
    let env_map: HashMap<String, String> = build_plugin_cli_env("my-plugin", |k| {
        fake_parent.get(k).map(std::ffi::OsString::from)
    })
    .into_iter()
    .map(|(k, v)| {
        (
            k.to_string_lossy().into_owned(),
            v.to_string_lossy().into_owned(),
        )
    })
    .collect();
    assert_eq!(env_map.get("PATH").map(String::as_str), Some("/usr/bin"));
    assert_eq!(env_map.get("HOME").map(String::as_str), Some("/home/user"));
    assert_eq!(
        env_map.get("VESTA_INVOKED_BY_PLUGIN").map(String::as_str),
        Some("my-plugin")
    );
    assert!(!env_map.contains_key("OPENAI_API_KEY"));
    assert!(!env_map.contains_key("GEMINI_API_KEY"));
    assert!(!env_map.contains_key("AWS_SECRET_ACCESS_KEY"));
}

#[cfg(unix)]
#[tokio::test]
async fn execute_plugin_cli_command_strips_secret_env_vars_in_subprocess() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let mock_cli = dir.path().join("env-check-cli");
    std::fs::write(
        &mock_cli,
        "#!/usr/bin/env python3\nimport json, os\nprint(json.dumps(dict(os.environ)))\n",
    )
    .unwrap();
    std::fs::set_permissions(&mock_cli, std::fs::Permissions::from_mode(0o755)).unwrap();

    let _lock = ENV_LOCK.lock().await;
    let _restore = EnvRestore(vec![("OPENAI_API_KEY", std::env::var_os("OPENAI_API_KEY"))]);
    // SAFETY: serialized under ENV_LOCK.
    unsafe {
        std::env::set_var("OPENAI_API_KEY", "sk-super-secret-value");
    }

    let exited = AtomicBool::new(false);
    let notify = Notify::new();
    let res = execute_plugin_cli_command(
        &mock_cli,
        "env-cli-plugin",
        "extract",
        &[],
        Duration::from_secs(5),
        &exited,
        &notify,
    )
    .await
    .unwrap();
    let stdout: serde_json::Value = serde_json::from_str(res["stdout"].as_str().unwrap()).unwrap();
    assert!(stdout.get("OPENAI_API_KEY").is_none());
    assert_eq!(stdout["VESTA_INVOKED_BY_PLUGIN"], "env-cli-plugin");
}

#[tokio::test]
async fn ui_get_values_drops_lock_before_await_and_accepts_string_rpc_id() {
    let latest_values = Arc::new(Mutex::new(HashMap::from([(
        "main".to_string(),
        serde_json::json!({ "query": "hello" }),
    )])));
    // Capacity 1 filled immediately so the second send inside `handle_request` suspends.
    let (stdin_tx, mut stdin_rx) = mpsc::channel::<String>(1);
    stdin_tx.send("prefill\n".to_string()).await.unwrap();

    let ctx = PluginHostRequestContext {
        plugin_id: "lock-test".to_string(),
        cli_scopes: vec![],
        cli_binary_override: None,
        cli_semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_PLUGIN_CLI)),
        latest_values: latest_values.clone(),
        stdin_tx,
        exited: Arc::new(AtomicBool::new(false)),
        shutdown_notify: Arc::new(Notify::new()),
    };

    let req_task = tokio::spawn(async move {
        ctx.handle_request(
            serde_json::json!("req-str-42"),
            "ui.getValues",
            Some(&serde_json::json!({ "screen": "main" })),
        )
        .await;
    });

    tokio::time::sleep(Duration::from_millis(30)).await;
    assert!(
        latest_values.try_lock().is_ok(),
        "latest_values mutex must be dropped before awaiting send_rpc_result"
    );

    let first = stdin_rx.recv().await.unwrap();
    assert_eq!(first, "prefill\n");
    let reply_line = stdin_rx.recv().await.unwrap();
    req_task.await.unwrap();

    let reply: serde_json::Value = serde_json::from_str(reply_line.trim()).unwrap();
    assert_eq!(reply["id"], "req-str-42");
    assert_eq!(reply["result"]["values"]["query"], "hello");
}

#[tokio::test]
async fn clean_stdout_eof_reaps_child_and_removes_process_entry() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = PluginRuntimeManager::new();
    let script = r#"
import json, sys
for line in sys.stdin:
    req = json.loads(line)
    if req.get("method") == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": {"ok": True}}), flush=True)
        break
"#;
    let manifest = python_manifest("clean-eof-plugin", script, vec![]);
    let _proc = runtime
        .ensure_running(&manifest, dir.path(), None, "en", &HashMap::new(), false)
        .await
        .unwrap();

    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while runtime
        .processes
        .lock()
        .await
        .contains_key("clean-eof-plugin")
        && tokio::time::Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        !runtime
            .processes
            .lock()
            .await
            .contains_key("clean-eof-plugin"),
        "clean stdout EOF must remove process entry from runtime.processes"
    );
}

#[tokio::test]
async fn cancelled_filter_interrupts_its_child_and_allows_restart() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = PluginRuntimeManager::new();
    let manifest = python_manifest(
        "cancel-filter",
        r#"
import json,sys,time
for line in sys.stdin:
    msg=json.loads(line)
    if msg["method"] == "flashcards.filter":
        time.sleep(20)
    print(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{}}),flush=True)
"#,
        vec!["flashcards:read"],
    );
    let settings = HashMap::new();
    let launch = || runtime.ensure_running(&manifest, dir.path(), None, "en", &settings, true);
    let first = launch().await.unwrap();
    let job = PluginRuntimeManager::send_raw_request(
        &first,
        "flashcards.filter",
        serde_json::json!({}),
        Duration::from_secs(30),
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(100), job)
            .await
            .is_err()
    );
    assert!(!first.is_alive());
    let second = launch().await.unwrap();
    assert!(second.is_alive());
    assert!(!Arc::ptr_eq(&first, &second));
    runtime.stop_plugin(&manifest.id).await;
}

#[test]
fn command_permissions_do_not_grant_other_workflows() {
    let scopes = normalize_plugin_scopes("test", &["VESTA:CLI:OCR".into()]).unwrap();
    assert!(allows_cli(&scopes, "ocr"));
    assert!(!allows_cli(&scopes, "translate"));
    assert!(allows_cli(&["vesta:cli".into()], "translate"));
    assert!(!allows_cli(&["vesta:cli".into()], "mcp"));
    assert!(normalize_plugin_scopes("test", &["vesta:cli:mcp".into()]).is_err());
}

#[tokio::test]
async fn safe_mode_blocks_before_creating_plugin_data() {
    // Use a separate test process so parallel tests never inherit the switch.
    if std::env::var_os("VESTA_TEST_SAFE_MODE_CHILD").is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("safe_mode_blocks_before_creating_plugin_data")
            .env("VESTA_TEST_SAFE_MODE_CHILD", "1")
            .env("VESTA_SAFE_MODE", "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let runtime = PluginRuntimeManager::new();
    let manifest = python_manifest("safe-mode", "raise SystemExit(1)", vec![]);
    let result = runtime
        .ensure_running(&manifest, dir.path(), None, "en", &HashMap::new(), false)
        .await;
    assert!(matches!(result, Err(error) if error.contains("VESTA_SAFE_MODE")));
    assert!(!dir.path().join("data").exists());
}
