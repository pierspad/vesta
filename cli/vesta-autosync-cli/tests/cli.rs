use std::process::Command;

#[test]
fn help_explains_on_demand_model_and_external_tool_requirements() {
    let output = Command::new(env!("CARGO_BIN_EXE_vesta-autosync"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(output.status.success());
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(help.contains("downloaded on demand"));
    assert!(help.contains("ffmpeg and ffprobe must be installed"));
}

#[test]
fn missing_subtitle_fails_without_touching_output_or_downloading_a_model() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("missing.srt");
    let media = dir.path().join("missing.mp4");
    let output = dir.path().join("synced.srt");
    std::fs::write(&output, "keep this output").unwrap();

    let result = Command::new(env!("CARGO_BIN_EXE_vesta-autosync"))
        .args([
            input.to_str().unwrap(),
            media.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
            "--quiet",
        ])
        .output()
        .unwrap();

    assert_eq!(result.status.code(), Some(1));
    assert!(result.stdout.is_empty());
    assert!(String::from_utf8_lossy(&result.stderr).contains("missing.srt"));
    assert_eq!(std::fs::read_to_string(output).unwrap(), "keep this output");
}

#[cfg(unix)]
#[test]
fn ctrl_c_cancels_analysis_with_130_and_preserves_output() {
    use std::{
        os::unix::fs::PermissionsExt,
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

    fn executable(path: &std::path::Path, script: &str) {
        std::fs::write(path, script).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn shell_quote(value: &std::path::Path) -> String {
        format!("'{}'", value.to_string_lossy().replace('\'', "'\\''"))
    }

    let dir = tempfile::tempdir().unwrap();
    let isolated_home = dir.path().join("home");
    let cache = dir.path().join("isolated-cache");
    let model = cache.join("whisper/ggml-base.bin");
    std::fs::create_dir_all(model.parent().unwrap()).unwrap();
    std::fs::write(&model, b"offline model stub").unwrap();
    // macOS resolves the cache under ~/Library/Caches instead of honoring
    // XDG_CACHE_HOME; seed both isolated locations so this test never needs
    // a real model cache or network access on any Unix host.
    let macos_model = isolated_home.join("Library/Caches/whisper/ggml-base.bin");
    std::fs::create_dir_all(macos_model.parent().unwrap()).unwrap();
    std::fs::write(&macos_model, b"offline model stub").unwrap();

    let input = dir.path().join("input.srt");
    let media = dir.path().join("media.mp4");
    let output = dir.path().join("output.srt");
    let handshake = dir.path().join("probe.started");
    let ffmpeg = dir.path().join("ffmpeg");
    let ffprobe = dir.path().join("ffprobe");
    std::fs::write(&input, "1\n00:00:01,000 --> 00:00:02,000\nHello\n").unwrap();
    std::fs::write(&output, "existing output").unwrap();
    executable(
        &ffmpeg,
        "#!/bin/sh\n[ \"$1\" = -version ] && exit 0\nexit 0\n",
    );
    executable(
        &ffprobe,
        &format!(
            "#!/bin/sh\nprintf started > {}\nexec sleep 30\n",
            shell_quote(&handshake)
        ),
    );

    let child = Command::new(env!("CARGO_BIN_EXE_vesta-autosync"))
        .args([
            input.to_str().unwrap(),
            media.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
            "--ffmpeg",
            ffmpeg.to_str().unwrap(),
            "--ffprobe",
            ffprobe.to_str().unwrap(),
            "--quiet",
        ])
        .env("HOME", &isolated_home)
        .env("XDG_CACHE_HOME", &cache)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut child = ChildGuard(Some(child));

    let handshake_deadline = Instant::now() + Duration::from_secs(5);
    while !handshake.exists() {
        assert!(Instant::now() < handshake_deadline, "ffprobe did not start");
        if let Some(status) = child.0.as_mut().unwrap().try_wait().unwrap() {
            panic!("CLI exited before ffprobe handshake: {status}");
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
    assert_eq!(result.status.code(), Some(130));
    assert!(result.stdout.is_empty());
    assert!(String::from_utf8_lossy(&result.stderr).contains("cancelled"));
    assert_eq!(std::fs::read_to_string(output).unwrap(), "existing output");
}

#[test]
fn cloud_flags_and_max_offset_are_documented_and_validated() {
    let help = Command::new(env!("CARGO_BIN_EXE_vesta-autosync"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    let help_text = String::from_utf8_lossy(&help.stdout);
    for flag in [
        "--provider",
        "--api-key",
        "--api-url",
        "--max-offset-secs",
        "--json",
    ] {
        assert!(help_text.contains(flag), "missing {flag} in:\n{help_text}");
    }

    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.srt");
    let media = dir.path().join("media.mp4");
    let output = dir.path().join("output.srt");
    std::fs::write(&input, "1\n00:00:01,000 --> 00:00:02,000\nHello\n").unwrap();
    std::fs::write(&output, "keep").unwrap();

    let bad_provider = Command::new(env!("CARGO_BIN_EXE_vesta-autosync"))
        .args([
            input.to_str().unwrap(),
            media.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
            "--provider",
            "bogus",
        ])
        .output()
        .unwrap();
    assert_eq!(bad_provider.status.code(), Some(2));

    let missing_key = Command::new(env!("CARGO_BIN_EXE_vesta-autosync"))
        .args([
            input.to_str().unwrap(),
            media.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
            "--provider",
            "openai",
        ])
        .output()
        .unwrap();
    assert_eq!(missing_key.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&missing_key.stderr).contains("--api-key"));
    assert_eq!(std::fs::read_to_string(&output).unwrap(), "keep");

    let missing_url = Command::new(env!("CARGO_BIN_EXE_vesta-autosync"))
        .args([
            input.to_str().unwrap(),
            media.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
            "--provider",
            "custom",
        ])
        .output()
        .unwrap();
    assert_eq!(missing_url.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&missing_url.stderr).contains("--api-url"));
    assert_eq!(std::fs::read_to_string(&output).unwrap(), "keep");

    // Anonymous custom endpoint skips Whisper model download completely and fails on missing ffmpeg.
    let empty_home = dir.path().join("empty_home");
    let empty_cache = dir.path().join("empty_cache");
    let skips_download = Command::new(env!("CARGO_BIN_EXE_vesta-autosync"))
        .args([
            input.to_str().unwrap(),
            media.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
            "--provider",
            "custom",
            "--api-url",
            "http://127.0.0.1:1/v1",
            "--max-offset-secs",
            "180",
            "--ffmpeg",
            dir.path().join("missing-ffmpeg").to_str().unwrap(),
            "--quiet",
        ])
        .env("HOME", &empty_home)
        .env("XDG_CACHE_HOME", &empty_cache)
        .output()
        .unwrap();
    assert_eq!(skips_download.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&skips_download.stderr);
    assert!(stderr.contains("FFmpeg is required"), "stderr: {stderr}");
    assert!(!stderr.contains("Model download failed"));
}

#[test]
fn json_missing_file_and_validation_failures_emit_single_result_line_and_empty_stderr() {
    let dir = tempfile::tempdir().unwrap();
    let missing_srt = dir.path().join("missing.srt");
    let media = dir.path().join("missing.mp4");
    let output = dir.path().join("synced.srt");
    std::fs::write(&output, "keep this output").unwrap();

    let missing_res = Command::new(env!("CARGO_BIN_EXE_vesta-autosync"))
        .args([
            missing_srt.to_str().unwrap(),
            media.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(missing_res.status.code(), Some(1));
    assert!(
        missing_res.stderr.is_empty(),
        "unexpected stderr: {}",
        String::from_utf8_lossy(&missing_res.stderr)
    );
    let stdout = String::from_utf8(missing_res.stdout).unwrap();
    let lines: Vec<_> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "unexpected JSON output: {stdout:?}");
    let terminal: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(terminal["event"], "result");
    assert_eq!(terminal["ok"], false);
    assert_eq!(terminal["cancelled"], false);
    assert!(terminal["error"].as_str().unwrap().contains("missing.srt"));
    assert_eq!(
        std::fs::read_to_string(&output).unwrap(),
        "keep this output"
    );

    // Validation failures in --json mode also stay on stdout with empty stderr.
    let val_res = Command::new(env!("CARGO_BIN_EXE_vesta-autosync"))
        .args([
            missing_srt.to_str().unwrap(),
            media.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
            "--provider",
            "openai",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(val_res.status.code(), Some(1));
    assert!(val_res.stderr.is_empty());
    let val_stdout = String::from_utf8(val_res.stdout).unwrap();
    let val_lines: Vec<_> = val_stdout.lines().collect();
    assert_eq!(val_lines.len(), 1, "unexpected JSON output: {val_stdout:?}");
    let val_terminal: serde_json::Value = serde_json::from_str(val_lines[0]).unwrap();
    assert_eq!(val_terminal["event"], "result");
    assert_eq!(val_terminal["ok"], false);
    assert_eq!(val_terminal["cancelled"], false);
    assert!(
        val_terminal["error"]
            .as_str()
            .unwrap()
            .contains("--api-key")
    );
}

#[cfg(unix)]
#[test]
fn json_sigint_emits_cancelled_terminal_record_without_stderr_noise() {
    use std::{
        os::unix::fs::PermissionsExt,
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

    fn executable(path: &std::path::Path, script: &str) {
        std::fs::write(path, script).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn shell_quote(value: &std::path::Path) -> String {
        format!("'{}'", value.to_string_lossy().replace('\'', "'\\''"))
    }

    let dir = tempfile::tempdir().unwrap();
    let isolated_home = dir.path().join("home");
    let cache = dir.path().join("isolated-cache");
    let model = cache.join("whisper/ggml-base.bin");
    std::fs::create_dir_all(model.parent().unwrap()).unwrap();
    std::fs::write(&model, b"offline model stub").unwrap();
    let macos_model = isolated_home.join("Library/Caches/whisper/ggml-base.bin");
    std::fs::create_dir_all(macos_model.parent().unwrap()).unwrap();
    std::fs::write(&macos_model, b"offline model stub").unwrap();

    let input = dir.path().join("input.srt");
    let media = dir.path().join("media.mp4");
    let output = dir.path().join("output.srt");
    let handshake = dir.path().join("probe.started");
    let ffmpeg = dir.path().join("ffmpeg");
    let ffprobe = dir.path().join("ffprobe");
    std::fs::write(&input, "1\n00:00:01,000 --> 00:00:02,000\nHello\n").unwrap();
    std::fs::write(&output, "existing output").unwrap();
    executable(
        &ffmpeg,
        "#!/bin/sh\n[ \"$1\" = -version ] && exit 0\nexit 0\n",
    );
    executable(
        &ffprobe,
        &format!(
            "#!/bin/sh\nprintf started > {}\nexec sleep 30\n",
            shell_quote(&handshake)
        ),
    );

    let child = Command::new(env!("CARGO_BIN_EXE_vesta-autosync"))
        .args([
            input.to_str().unwrap(),
            media.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
            "--ffmpeg",
            ffmpeg.to_str().unwrap(),
            "--ffprobe",
            ffprobe.to_str().unwrap(),
            "--json",
        ])
        .env("HOME", &isolated_home)
        .env("XDG_CACHE_HOME", &cache)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut child = ChildGuard(Some(child));

    let handshake_deadline = Instant::now() + Duration::from_secs(5);
    while !handshake.exists() {
        assert!(Instant::now() < handshake_deadline, "ffprobe did not start");
        if let Some(status) = child.0.as_mut().unwrap().try_wait().unwrap() {
            panic!("CLI exited before ffprobe handshake: {status}");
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
    assert_eq!(result.status.code(), Some(130));
    assert!(
        result.stderr.is_empty(),
        "unexpected stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let stdout = String::from_utf8(result.stdout).unwrap();
    let records: Vec<serde_json::Value> = stdout
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(!records.is_empty(), "expected terminal JSON: {stdout}");
    for progress in &records[..records.len() - 1] {
        assert_eq!(progress["event"], "progress");
        assert!(progress["stage"].is_string());
        assert!(progress["message"].is_string());
        assert!(progress["percentage"].is_number());
    }
    let terminal = records.last().unwrap();
    assert_eq!(terminal["event"], "result");
    assert_eq!(terminal["ok"], false);
    assert_eq!(terminal["cancelled"], true);
    assert!(terminal["error"].as_str().unwrap().contains("cancelled"));
    assert_eq!(std::fs::read_to_string(output).unwrap(), "existing output");
}
