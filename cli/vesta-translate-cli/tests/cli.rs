use std::process::Command;

fn subtitle(text: &str) -> String {
    format!("1\n00:00:01,000 --> 00:00:02,000\n{text}\n")
}

fn config(path: &std::path::Path, url: &str) {
    std::fs::write(
        path,
        format!(
            "[translation]\nbatch_size = 1\n\n[[tiers]]\n[[tiers.entries]]\nprovider = \"local\"\nmodel = \"offline-test\"\napi_url = \"{url}\"\nrpm = 0\n"
        ),
    )
    .unwrap();
}

#[test]
fn language_list_is_a_standalone_mode_and_rejects_ignored_options() {
    let help = Command::new(env!("CARGO_BIN_EXE_vesta-translate"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("--language-list is standalone"));

    let dir = tempfile::tempdir().unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_vesta-translate"))
        .current_dir(dir.path())
        .arg("--language-list")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stdout).contains("English"));
    assert!(!dir.path().join("config.toml").exists());

    let invalid = Command::new(env!("CARGO_BIN_EXE_vesta-translate"))
        .args(["--language-list", "--check-missing", "translated.srt"])
        .output()
        .unwrap();
    assert_eq!(invalid.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("cannot be used with"));
}

#[test]
fn incomplete_check_returns_failure_for_scripts() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("original.srt");
    let translated = dir.path().join("translated.srt");
    std::fs::write(
        &input,
        "1\n00:00:01,000 --> 00:00:02,000\nOne\n\n2\n00:00:03,000 --> 00:00:04,000\nTwo\n",
    )
    .unwrap();
    std::fs::write(&translated, subtitle("Uno")).unwrap();

    let result = Command::new(env!("CARGO_BIN_EXE_vesta-translate"))
        .current_dir(dir.path())
        .args([
            "--input",
            input.to_str().unwrap(),
            "--check-missing",
            translated.to_str().unwrap(),
        ])
        .output()
        .unwrap();

    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stdout).contains("Found 1 missing subtitles"));
    assert!(result.stderr.is_empty());
}

#[test]
#[cfg(unix)]
fn output_symlink_to_input_is_rejected_before_translation() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("movie.srt");
    let output_alias = dir.path().join("movie-alias.srt");
    let configuration = dir.path().join("config.toml");
    std::fs::write(&input, subtitle("Hello")).unwrap();
    symlink(&input, &output_alias).unwrap();
    config(&configuration, "http://127.0.0.1:1/v1");
    let before = std::fs::read(&input).unwrap();

    let result = Command::new(env!("CARGO_BIN_EXE_vesta-translate"))
        .current_dir(dir.path())
        .args([
            "--input",
            input.to_str().unwrap(),
            "--language",
            "it",
            "--config",
            configuration.to_str().unwrap(),
            "--output",
            output_alias.to_str().unwrap(),
        ])
        .output()
        .unwrap();

    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("same file"));
    assert_eq!(std::fs::read(input).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn output_hardlink_to_input_is_rejected_before_translation() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("movie.srt");
    let output_alias = dir.path().join("movie-hardlink.srt");
    let configuration = dir.path().join("config.toml");
    std::fs::write(&input, subtitle("Hello")).unwrap();
    std::fs::hard_link(&input, &output_alias).unwrap();
    config(&configuration, "http://127.0.0.1:1/v1");
    let before = std::fs::read(&input).unwrap();

    let result = Command::new(env!("CARGO_BIN_EXE_vesta-translate"))
        .current_dir(dir.path())
        .args([
            "--input",
            input.to_str().unwrap(),
            "--language",
            "it",
            "--config",
            configuration.to_str().unwrap(),
            "--output",
            output_alias.to_str().unwrap(),
        ])
        .output()
        .unwrap();

    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("same file"));
    assert_eq!(std::fs::read(input).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn ctrl_c_cancels_translation_with_130_and_keeps_last_checkpoint() {
    use std::{
        io::Read,
        process::{Child, Stdio},
        thread,
        time::{Duration, Instant},
    };

    struct ChildGuard(Option<Child>);

    impl Drop for ChildGuard {
        fn drop(&mut self) {
            if let Some(mut child) = self.0.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("movie.srt");
    let output = dir.path().join("movie.it.srt");
    let configuration = dir.path().join("config.toml");
    let handshake = dir.path().join("request.started");
    let before = subtitle("Old translation");
    std::fs::write(
        &input,
        "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n2\n00:00:03,000 --> 00:00:04,000\nWorld\n\n3\n00:00:05,000 --> 00:00:06,000\nThird\n\n4\n00:00:07,000 --> 00:00:08,000\nFourth\n",
    )
    .unwrap();
    std::fs::write(&output, &before).unwrap();

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    config(&configuration, &url);
    let server_handshake = handshake.clone();
    let server = thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let (mut stream, _) = loop {
            match listener.accept() {
                Ok(connection) => break connection,
                Err(error)
                    if error.kind() == std::io::ErrorKind::WouldBlock
                        && Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("Expected local translation request: {error}"),
            }
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut buffer = [0; 4096];
        assert!(stream.read(&mut buffer).unwrap() > 0);
        std::fs::write(server_handshake, b"request received").unwrap();
        loop {
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    });

    let child = Command::new(env!("CARGO_BIN_EXE_vesta-translate"))
        .current_dir(dir.path())
        .args([
            "--input",
            input.to_str().unwrap(),
            "--language",
            "it",
            "--config",
            configuration.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut child = ChildGuard(Some(child));

    let handshake_deadline = Instant::now() + Duration::from_secs(5);
    while !handshake.exists() {
        assert!(
            Instant::now() < handshake_deadline,
            "provider request did not start"
        );
        if let Some(status) = child.0.as_mut().unwrap().try_wait().unwrap() {
            panic!("CLI exited before provider handshake: {status}");
        }
        thread::sleep(Duration::from_millis(10));
    }

    let signal = Command::new("kill")
        .args(["-INT", &child.0.as_ref().unwrap().id().to_string()])
        .status()
        .unwrap();
    assert!(signal.success(), "failed to send SIGINT to CLI child");

    let exit_deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if child.0.as_mut().unwrap().try_wait().unwrap().is_some() {
            break;
        }
        assert!(
            Instant::now() < exit_deadline,
            "CLI did not exit after SIGINT"
        );
        thread::sleep(Duration::from_millis(10));
    }

    let result = child.0.take().unwrap().wait_with_output().unwrap();
    server.join().unwrap();
    assert_eq!(result.status.code(), Some(130));
    assert!(String::from_utf8_lossy(&result.stderr).contains("cancelled"));
    assert_eq!(std::fs::read_to_string(output).unwrap(), before);
}

#[test]
fn json_mode_emits_jsonl_progress_and_results_with_empty_stderr() {
    use std::{
        io::{Read, Write},
        thread,
        time::{Duration, Instant},
    };

    // --language-list --json
    let lang_out = Command::new(env!("CARGO_BIN_EXE_vesta-translate"))
        .args(["--language-list", "--json"])
        .output()
        .unwrap();
    assert!(lang_out.status.success());
    assert!(lang_out.stderr.is_empty());
    let lang_json: serde_json::Value = serde_json::from_slice(&lang_out.stdout).unwrap();
    assert_eq!(lang_json["event"], "result");
    assert_eq!(lang_json["ok"], true);
    assert!(lang_json["outcome"]["languages"].as_array().unwrap().len() >= 10);

    // --check-missing --json (incomplete + complete)
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("original.srt");
    let translated = dir.path().join("translated.srt");
    std::fs::write(
        &input,
        "1\n00:00:01,000 --> 00:00:02,000\nOne\n\n2\n00:00:03,000 --> 00:00:04,000\nTwo\n",
    )
    .unwrap();
    std::fs::write(&translated, subtitle("Uno")).unwrap();

    let incomplete = Command::new(env!("CARGO_BIN_EXE_vesta-translate"))
        .args([
            "--input",
            input.to_str().unwrap(),
            "--check-missing",
            translated.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(incomplete.status.code(), Some(1));
    assert!(incomplete.stderr.is_empty());
    let inc_json: serde_json::Value = serde_json::from_slice(&incomplete.stdout).unwrap();
    assert_eq!(inc_json["event"], "result");
    assert_eq!(inc_json["ok"], false);
    assert_eq!(inc_json["cancelled"], false);
    assert_eq!(inc_json["outcome"]["missing_ids"], serde_json::json!([2]));

    // Translation --json end-to-end against mock local provider.
    let single_input = dir.path().join("single.srt");
    let output_path = dir.path().join("single.it.srt");
    let configuration = dir.path().join("config.toml");
    std::fs::write(&single_input, subtitle("Hello")).unwrap();

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    config(&configuration, &url);
    let body = serde_json::json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": serde_json::json!([{"id": 1, "text": "Ciao"}]).to_string()
            }
        }]
    })
    .to_string();
    let server = thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("Expected local translation request: {e}"),
            }
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut buf = [0; 8192];
        assert!(stream.read(&mut buf).unwrap() > 0);
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });

    let tx = Command::new(env!("CARGO_BIN_EXE_vesta-translate"))
        .args([
            "--input",
            single_input.to_str().unwrap(),
            "--language",
            "it",
            "--config",
            configuration.to_str().unwrap(),
            "--output",
            output_path.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    server.join().unwrap();
    assert!(
        tx.status.success(),
        "{}",
        String::from_utf8_lossy(&tx.stderr)
    );
    assert!(tx.stderr.is_empty());
    let lines: Vec<serde_json::Value> = String::from_utf8_lossy(&tx.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert!(lines.len() >= 2);
    assert!(lines[..lines.len() - 1].iter().all(|v| {
        v["event"] == "progress"
            && v["stage"] == "translating"
            && v["message"].is_string()
            && v["percentage"].is_f64()
            && v["current_batch"].is_u64()
            && v["total_batches"].is_u64()
    }));
    let result = lines.last().unwrap();
    assert_eq!(result["event"], "result");
    assert_eq!(result["ok"], true);
    assert_eq!(result["outcome"]["translated_subtitles"], 1);

    // Missing config error in --json mode emits JSON result and empty stderr.
    let bad = Command::new(env!("CARGO_BIN_EXE_vesta-translate"))
        .args([
            "--input",
            single_input.to_str().unwrap(),
            "--language",
            "it",
            "--config",
            dir.path().join("missing.toml").to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(1));
    assert!(bad.stderr.is_empty());
    let bad_json: serde_json::Value = serde_json::from_slice(&bad.stdout).unwrap();
    assert_eq!(bad_json["event"], "result");
    assert_eq!(bad_json["ok"], false);
    assert_eq!(bad_json["cancelled"], false);
    assert!(!bad_json["error"].as_str().unwrap().is_empty());
}
