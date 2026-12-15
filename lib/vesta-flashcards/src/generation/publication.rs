//! Own staging and publish complete exports using each format's rollback contract.
use super::*;

fn safe_deck_stem(deck_name: &str) -> String {
    let sanitized = sanitize_filename(deck_name);
    if sanitized.trim().is_empty() {
        "Vesta".to_string()
    } else {
        sanitized
    }
}

pub(super) struct PublishedExport {
    pub tsv_path: Option<String>,
    pub apkg_path: Option<String>,
    pub size_bytes: u64,
}

pub(super) fn publish_export(
    config: &FlashcardConfig,
    matched: &[MatchedLine],
    workspace: ExportWorkspace,
    cancel: &CancellationToken,
) -> Result<Option<PublishedExport>, String> {
    let ExportWorkspace {
        directory: media_workspace,
        output: output_dir,
        media: media_dir,
    } = workspace;
    let export_format = config.export_format.as_deref().unwrap_or("tsv");
    let media_size_bytes = if export_format == "apkg" {
        0
    } else {
        dir_size_bytes(&media_dir)
    };
    let mut tsv_path_result: Option<String> = None;
    let mut apkg_path_result: Option<String> = None;
    let deck_stem = safe_deck_stem(&config.deck_name);

    if export_format == "apkg" {
        let apkg_path = output_dir.join(format!("{deck_stem}.apkg"));
        if cancel.is_cancelled() {
            return Ok(None);
        }
        generate_apkg(matched, config, &media_dir, &apkg_path)?;
        apkg_path_result = Some(apkg_path.to_string_lossy().to_string());
    } else {
        let media_str = media_dir.to_str().unwrap_or("");
        let tsv_content = generate_tsv(matched, config, media_str, media_str, media_str);
        let tsv_path = output_dir.join(format!("{deck_stem}.tsv"));
        if cancel.is_cancelled() {
            return Ok(None);
        }
        let final_media_dir = output_dir.join(format!("{deck_stem}.media"));
        tsv_publication::publish(
            media_workspace,
            &final_media_dir,
            &tsv_path,
            tsv_content.as_bytes(),
        )?;
        tsv_path_result = Some(tsv_path.to_string_lossy().to_string());
    }

    // Exact, unlike a pre-generation estimate: the bytes are already on disk.
    // An apkg is self-contained; a TSV leaves its media loose in media_dir.
    let output_size_bytes = match &apkg_path_result {
        Some(path) => std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
        None => media_size_bytes,
    };

    Ok(Some(PublishedExport {
        tsv_path: tsv_path_result,
        apkg_path: apkg_path_result,
        size_bytes: output_size_bytes,
    }))
}

pub(super) struct ExportWorkspace {
    directory: tempfile::TempDir,
    output: PathBuf,
    pub media: PathBuf,
}

impl ExportWorkspace {
    pub async fn new(config: &FlashcardConfig) -> Result<Self, String> {
        let output_dir = PathBuf::from(&config.output_dir);
        let export_format = config.export_format.as_deref().unwrap_or("tsv").to_string();

        tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(&output_dir).map_err(|e| {
                format!(
                    "Cannot create output directory '{}': {e}",
                    output_dir.display()
                )
            })?;

            let media_workspace = if export_format == "apkg" {
                tempfile::tempdir()
            } else {
                tempfile::Builder::new()
                    .prefix(".vesta-export-")
                    .tempdir_in(&output_dir)
            }
            .map_err(|error| format!("Cannot create media staging directory: {error}"))?;
            let media_dir = media_workspace.path().join("collection.media");
            std::fs::create_dir_all(&media_dir)
                .map_err(|e| format!("Cannot create output dir: {}", e))?;

            Ok(Self {
                directory: media_workspace,
                output: output_dir,
                media: media_dir,
            })
        })
        .await
        .map_err(|error| format!("Export workspace task failed: {error}"))?
    }
}

/// Total size of the files directly inside `dir`, ignoring anything it cannot
/// stat. Media directories are flat, so this does not recurse.
fn dir_size_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_deck_name_uses_non_empty_fallback_stem() {
        assert_eq!(safe_deck_stem(""), "Vesta");
        assert_eq!(safe_deck_stem("   "), "Vesta");
        assert!(!safe_deck_stem("///").is_empty());
    }

    #[tokio::test]
    async fn publish_export_with_empty_deck_name_writes_named_outputs() {
        let dir = tempfile::tempdir().unwrap();
        let config = FlashcardConfig {
            output_dir: dir.path().to_string_lossy().into_owned(),
            deck_name: "   ".into(),
            export_format: Some("tsv".into()),
            ..FlashcardConfig::default()
        };
        let workspace = ExportWorkspace::new(&config).await.unwrap();
        let matched = vec![MatchedLine {
            index: 0,
            subs1: SubEntry {
                id: 1,
                start_ms: 0,
                end_ms: 1000,
                text: "Hello".into(),
                actor: None,
                style: None,
                active: true,
            },
            subs2: None,
            active: true,
            excluded_by: None,
            leading_context: Vec::new(),
            trailing_context: Vec::new(),
        }];
        let published = publish_export(&config, &matched, workspace, &CancellationToken::new())
            .unwrap()
            .unwrap();
        let tsv_path = PathBuf::from(published.tsv_path.unwrap());
        assert_eq!(
            tsv_path.file_name().and_then(|n| n.to_str()),
            Some("Vesta.tsv")
        );
        assert!(dir.path().join("Vesta.media").is_dir());
    }
}
