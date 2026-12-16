use serde::Serialize;
use std::{
    fs::{File, OpenOptions},
    io::{Seek, Write},
    path::PathBuf,
    sync::Mutex,
};
use tauri::{AppHandle, Manager};

#[derive(Default)]
struct Recorder {
    path: Option<PathBuf>,
    file: Option<File>,
}
static RECORDER: Mutex<Recorder> = Mutex::new(Recorder {
    path: None,
    file: None,
});

#[derive(Serialize)]
pub struct RecordingStatus {
    path: Option<String>,
    recording: bool,
}

#[tauri::command]
pub fn support_log_status() -> Result<RecordingStatus, String> {
    let recorder = RECORDER.lock().unwrap_or_else(|e| e.into_inner());
    Ok(RecordingStatus {
        path: recorder
            .path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned()),
        recording: recorder.file.is_some(),
    })
}

#[tauri::command]
pub fn support_log_start(app: AppHandle) -> Result<String, String> {
    let mut recorder = RECORDER.lock().unwrap_or_else(|e| e.into_inner());
    if recorder.file.is_some()
        && let Some(ref path) = recorder.path
    {
        return Ok(path.to_string_lossy().into_owned());
    }
    let folder = app
        .path()
        .app_log_dir()
        .map_err(|e| e.to_string())?
        .join("support");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    // Sortable UTC date/time; hyphens keep the filename valid on Windows.
    // Nanoseconds distinguish consecutive sessions without opaque epoch identifiers.
    let timestamp = time::OffsetDateTime::now_utc()
        .format(time::macros::format_description!(
            "[year]-[month]-[day]_[hour]-[minute]-[second].[subsecond digits:9]"
        ))
        .map_err(|e| e.to_string())?;
    let path = folder.join(format!("vesta-session-{timestamp}.jsonl"));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| e.to_string())?;
    let header = serde_json::json!({ "event": "session-start", "version": env!("CARGO_PKG_VERSION"), "os": std::env::consts::OS, "arch": std::env::consts::ARCH });
    writeln!(file, "{header}").map_err(|e| e.to_string())?;
    file.flush().map_err(|e| e.to_string())?;
    recorder.path = Some(path.clone());
    recorder.file = Some(file);
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn support_log_append(path: String, entries: Vec<String>) -> Result<(), String> {
    if entries.len() > 200 {
        return Err("Too many log entries".into());
    }
    let mut recorder = RECORDER.lock().unwrap_or_else(|e| e.into_inner());
    if recorder.path.as_deref() != Some(std::path::Path::new(&path)) {
        return Err("Recording session changed".into());
    }
    let file = recorder.file.as_mut().ok_or("Recording stopped")?;
    let mut batch = Vec::new();
    for entry in entries {
        if entry.len() > 16_384 {
            return Err("Log entry too large".into());
        }
        let value: serde_json::Value = serde_json::from_str(&entry).map_err(|e| e.to_string())?;
        writeln!(batch, "{value}").map_err(|e| e.to_string())?;
    }
    let offset = file.stream_position().map_err(|e| e.to_string())?;
    if let Err(error) = file.write_all(&batch).and_then(|()| file.flush()) {
        // Retried batches must not duplicate entries written before the failure.
        file.set_len(offset)
            .and_then(|()| file.seek(std::io::SeekFrom::Start(offset)))
            .map_err(|rollback| {
                format!("Log write failed: {error}; rollback failed: {rollback}")
            })?;
        return Err(error.to_string());
    }
    Ok(())
}

#[tauri::command]
pub fn support_log_stop() -> Result<(), String> {
    let mut recorder = RECORDER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(file) = recorder.file.as_mut() {
        file.flush().map_err(|e| e.to_string())?;
    }
    recorder.file = None;
    Ok(())
}

#[tauri::command]
pub fn support_log_export(destination: String) -> Result<String, String> {
    let mut recorder = RECORDER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(file) = recorder.file.as_mut() {
        file.flush().map_err(|e| e.to_string())?;
    }
    let source = recorder.path.as_ref().ok_or("No recorded session")?;
    let destination = PathBuf::from(destination);
    if source != &destination {
        std::fs::copy(source, &destination).map_err(|e| e.to_string())?;
    }
    Ok(destination.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn logs_survive_stop_and_export_and_reject_other_sessions() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("recorded.jsonl");
        {
            let mut recorder = RECORDER.lock().unwrap();
            recorder.path = Some(source.clone());
            recorder.file = Some(File::create(&source).unwrap());
        }
        assert!(support_log_append("wrong-session".into(), vec!["{}".into()]).is_err());
        support_log_append(
            source.to_string_lossy().into_owned(),
            vec![r#"{"kind":"error","message":"test"}"#.into()],
        )
        .unwrap();
        let contents = std::fs::read(&source).unwrap();
        assert!(
            support_log_append(
                source.to_string_lossy().into_owned(),
                vec!["{}".into(), "invalid JSON".into()],
            )
            .is_err()
        );
        assert_eq!(std::fs::read(&source).unwrap(), contents);
        let destination = temp.path().join("exported.jsonl");
        support_log_export(destination.to_string_lossy().into_owned()).unwrap();
        assert_eq!(
            std::fs::read(&source).unwrap(),
            std::fs::read(destination).unwrap()
        );
        assert!(support_log_status().unwrap().recording);
        support_log_stop().unwrap();
        assert!(!support_log_status().unwrap().recording);
        assert!(source.exists());
        assert!(
            support_log_append(source.to_string_lossy().into_owned(), vec!["{}".into()]).is_err()
        );
        let mut recorder = RECORDER.lock().unwrap();
        *recorder = Recorder::default();
    }
}
