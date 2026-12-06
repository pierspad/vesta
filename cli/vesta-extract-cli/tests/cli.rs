use std::process::Command;

#[test]
fn help_describes_both_file_modes_and_embedded_modes_reject_unused_format() {
    let help = Command::new(env!("CARGO_BIN_EXE_vesta-extract"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    let help_text = String::from_utf8_lossy(&help.stdout);
    assert!(help_text.contains("SRT file to read, or media container"));
    assert!(help_text.contains("--track requires --output"));
    assert!(help_text.contains("ffprobe"));
    assert!(help_text.contains("Output must be a different file"));

    let invalid = Command::new(env!("CARGO_BIN_EXE_vesta-extract"))
        .args(["--input", "film.mkv", "--list-tracks", "--format", "json"])
        .output()
        .unwrap();
    assert_eq!(invalid.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("cannot be used with"));
}

#[test]
fn json_stdout_is_machine_readable() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.srt");
    std::fs::write(&input, "1\n00:00:01,000 --> 00:00:02,000\n日本語\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_vesta-extract"))
        .args(["--input", input.to_str().unwrap(), "--format", "json"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["1"]["text"], "日本語");
}

#[test]
fn invalid_format_is_rejected_before_opening_input() {
    let output = Command::new(env!("CARGO_BIN_EXE_vesta-extract"))
        .args(["--input", "missing.srt", "--format", "typo"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("typo"));
}

#[test]
fn missing_input_does_not_overwrite_output() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("missing.srt");
    let destination = dir.path().join("output.json");
    std::fs::write(&destination, "existing").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_vesta-extract"))
        .args([
            "--input",
            input.to_str().unwrap(),
            "--output",
            destination.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("missing.srt"));
    assert_eq!(std::fs::read_to_string(destination).unwrap(), "existing");
}

#[test]
fn output_cannot_replace_the_input_file() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.srt");
    let original = "1\n00:00:01,000 --> 00:00:02,000\nHello\n";
    std::fs::write(&input, original).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_vesta-extract"))
        .args([
            "--input",
            input.to_str().unwrap(),
            "--format",
            "json",
            "--output",
            input.to_str().unwrap(),
        ])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("same file"));
    assert_eq!(std::fs::read_to_string(input).unwrap(), original);
}

#[test]
fn json_flag_emits_jsonl_progress_and_terminal_result_with_empty_stderr() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.srt");
    std::fs::write(&input, "1\n00:00:01,000 --> 00:00:02,000\n日本語\n").unwrap();

    let stats_run = Command::new(env!("CARGO_BIN_EXE_vesta-extract"))
        .args([
            "--input",
            input.to_str().unwrap(),
            "--format",
            "stats",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        stats_run.status.success(),
        "{}",
        String::from_utf8_lossy(&stats_run.stderr)
    );
    assert!(stats_run.stderr.is_empty());
    let lines: Vec<serde_json::Value> = String::from_utf8_lossy(&stats_run.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(lines.len() >= 3);
    assert_eq!(lines[0]["event"], "progress");
    assert_eq!(lines[0]["stage"], "parsing");
    assert_eq!(lines[1]["event"], "progress");
    assert_eq!(lines[1]["stage"], "formatting");
    let terminal = lines.last().unwrap();
    assert_eq!(terminal["event"], "result");
    assert_eq!(terminal["ok"], true);
    assert_eq!(terminal["outcome"]["format"], "stats");
    assert_eq!(terminal["outcome"]["subtitle_count"], 1);
    assert_eq!(terminal["outcome"]["stats"]["total_count"], 1);

    // Runtime error in --json mode emits terminal JSON error and leaves stderr empty.
    let missing = dir.path().join("missing.srt");
    let err_run = Command::new(env!("CARGO_BIN_EXE_vesta-extract"))
        .args(["--input", missing.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert_eq!(err_run.status.code(), Some(1));
    assert!(err_run.stderr.is_empty());
    let err_lines: Vec<serde_json::Value> = String::from_utf8_lossy(&err_run.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let err_json = err_lines.last().unwrap();
    assert_eq!(err_json["event"], "result");
    assert_eq!(err_json["ok"], false);
    assert_eq!(err_json["cancelled"], false);
    assert!(err_json["error"].as_str().unwrap().contains("missing.srt"));
}

#[cfg(unix)]
#[test]
fn json_flag_supports_list_tracks_and_track_extraction() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let media = dir.path().join("movie.mkv");
    let out_srt = dir.path().join("extracted.srt");
    std::fs::write(&media, b"stub").unwrap();

    let ffprobe = dir.path().join("ffprobe-stub");
    std::fs::write(
        &ffprobe,
        concat!(
            "#!/bin/sh\n",
            "printf '{\"streams\":[{\"index\":2,\"codec_name\":\"subrip\",\"tags\":{\"language\":\"eng\",\"title\":\"English\"}}]}'\n",
        ),
    )
    .unwrap();
    std::fs::set_permissions(&ffprobe, std::fs::Permissions::from_mode(0o700)).unwrap();

    let ffmpeg = dir.path().join("ffmpeg-stub");
    std::fs::write(
        &ffmpeg,
        concat!(
            "#!/bin/sh\n",
            "for last; do :; done\n",
            "printf '1\\n00:00:01,000 --> 00:00:02,000\\nHello\\n' > \"$last\"\n",
        ),
    )
    .unwrap();
    std::fs::set_permissions(&ffmpeg, std::fs::Permissions::from_mode(0o700)).unwrap();

    let list_out = Command::new(env!("CARGO_BIN_EXE_vesta-extract"))
        .args([
            "--input",
            media.to_str().unwrap(),
            "--list-tracks",
            "--ffprobe",
            ffprobe.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        list_out.status.success(),
        "{}",
        String::from_utf8_lossy(&list_out.stderr)
    );
    assert!(list_out.stderr.is_empty());
    let list_lines: Vec<serde_json::Value> = String::from_utf8_lossy(&list_out.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(list_lines[0]["event"], "progress");
    assert_eq!(list_lines[0]["stage"], "probing");
    assert_eq!(list_lines.last().unwrap()["event"], "result");
    assert_eq!(list_lines.last().unwrap()["ok"], true);
    assert_eq!(
        list_lines.last().unwrap()["outcome"]["tracks"][0]["index"],
        2
    );

    let track_out = Command::new(env!("CARGO_BIN_EXE_vesta-extract"))
        .args([
            "--input",
            media.to_str().unwrap(),
            "--track",
            "2",
            "--output",
            out_srt.to_str().unwrap(),
            "--ffmpeg",
            ffmpeg.to_str().unwrap(),
            "--ffprobe",
            ffprobe.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        track_out.status.success(),
        "{}",
        String::from_utf8_lossy(&track_out.stderr)
    );
    assert!(track_out.stderr.is_empty());
    let track_lines: Vec<serde_json::Value> = String::from_utf8_lossy(&track_out.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(track_lines[0]["event"], "progress");
    assert_eq!(track_lines[0]["stage"], "extracting");
    assert_eq!(track_lines.last().unwrap()["event"], "result");
    assert_eq!(track_lines.last().unwrap()["ok"], true);
    assert_eq!(track_lines.last().unwrap()["outcome"]["track"], 2);
    assert!(out_srt.is_file());
}
