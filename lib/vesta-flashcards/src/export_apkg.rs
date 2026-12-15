use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};

use super::export_tsv::{render_text_with_context, sanitize_filename};
use super::media::{MediaKind, media_filename, ms_to_ffmpeg_ts, video_clip_extension};
use super::types::*;
mod database;
mod dictionary;
mod model;
mod package;
use database::{CollectionMetadata, NoteRecord};
use model::build_collection_metadata;

static NEXT_APKG_ID: AtomicI64 = AtomicI64::new(0);

fn reserve_note_id_block(count: usize) -> i64 {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    let floor = now_ms;
    let count = (count as i64).max(1);
    let mut prev = NEXT_APKG_ID.load(Ordering::Relaxed);
    loop {
        let start = floor.max(prev);
        let next = start.saturating_add(count);
        match NEXT_APKG_ID.compare_exchange_weak(prev, next, Ordering::SeqCst, Ordering::Relaxed) {
            Ok(_) => return start,
            Err(actual) => prev = actual,
        }
    }
}

fn apkg_guid(note_id: i64, deck_id: i64, seq: usize) -> String {
    let bytes = sha1_smol::Sha1::from(format!("{note_id}:{deck_id}:{seq}"))
        .digest()
        .bytes();
    format!(
        "{:016x}",
        u64::from_be_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7]
        ])
    )
}

fn stable_id(seed: &str, band_base: i64) -> i64 {
    let mut hash: u64 = 0;
    for byte in seed.bytes() {
        hash = hash.wrapping_mul(31).wrapping_add(byte as u64);
    }
    (hash % 1_000_000_000) as i64 + band_base
}

fn escape_html_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' | '\n' => out.push(' '),
            _ => out.push(ch),
        }
    }
    out
}

fn collect_media_field(
    media_dir: &Path,
    filename: String,
    render: impl FnOnce(&str) -> String,
    media_map: &mut std::collections::HashMap<String, String>,
    media_files: &mut Vec<(String, PathBuf)>,
    media_idx: &mut u64,
) -> String {
    let file_path = media_dir.join(&filename);
    if file_path.exists() {
        let rendered = render(&filename);
        let key = media_idx.to_string();
        media_map.insert(key.clone(), filename);
        media_files.push((key, file_path));
        *media_idx += 1;
        rendered
    } else {
        String::new()
    }
}

pub(crate) fn generate_apkg(
    lines: &[MatchedLine],
    config: &FlashcardConfig,
    media_dir: &Path,
    output_path: &Path,
) -> Result<(), String> {
    use std::collections::HashMap;

    let active_lines: Vec<&MatchedLine> = lines.iter().filter(|l| l.active).collect();
    if active_lines.is_empty() {
        return Err("No active lines to export".to_string());
    }

    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;

    let note_type_name = config.note_type_name.as_deref().unwrap_or("subs2srs");

    let deck_display_name = if config.deck_name.trim().is_empty() {
        "Vesta"
    } else {
        config.deck_name.as_str()
    };
    let deck_id: i64 = stable_id(deck_display_name, 1_000_000);
    let model_id: i64 = stable_id(note_type_name, 2_000_000_000);
    let deck_sanitized = sanitize_filename(&config.deck_name);
    let deck_tag_escaped = escape_html_text(deck_display_name);
    let ep = config.episode_number;

    let tmp_dir = tempfile::tempdir().map_err(|e| format!("Cannot create temp dir: {e}"))?;
    let db_path = tmp_dir.path().join("collection.anki2");

    let (conf_json, models_json, decks_json, dconf_json) =
        build_collection_metadata(config, timestamp, deck_id, model_id);
    let mut notes = Vec::with_capacity(active_lines.len());
    let mut media_map: HashMap<String, String> = HashMap::new();
    let mut media_files: Vec<(String, PathBuf)> = Vec::new();
    let mut media_idx = 0u64;
    let note_id_base = reserve_note_id_block(active_lines.len());

    for (seq, line) in active_lines.iter().enumerate() {
        let note_id = note_id_base.saturating_add(seq as i64);
        let card_id = note_id;
        let seq_num = seq + 1;
        let start_ts = ms_to_ffmpeg_ts(line.subs1.start_ms);
        let of = &config.output_fields;
        let mut fields: Vec<String> = Vec::with_capacity(9);

        if of.include_subs1 {
            fields.push(render_text_with_context(
                &line.subs1.text,
                line,
                lines,
                |m| Some(m.subs1.text.as_str()),
                "class=\"context\"",
                false,
                true,
            ));
        }
        if of.include_subs2 {
            fields.push(match &line.subs2 {
                Some(s2) => render_text_with_context(
                    &s2.text,
                    line,
                    lines,
                    |m| m.subs2.as_ref().map(|s| s.text.as_str()),
                    "class=\"context\"",
                    false,
                    true,
                ),
                None => String::new(),
            });
        }
        if of.include_audio {
            if config.generate_audio {
                fields.push(collect_media_field(
                    media_dir,
                    media_filename(
                        MediaKind::Audio(config.audio_format),
                        &deck_sanitized,
                        ep,
                        seq_num,
                    ),
                    |name| format!("[sound:{name}]"),
                    &mut media_map,
                    &mut media_files,
                    &mut media_idx,
                ));
            } else {
                fields.push(String::new());
            }
        }
        if of.include_snapshot {
            if config.generate_snapshots {
                fields.push(collect_media_field(
                    media_dir,
                    media_filename(
                        MediaKind::Snapshot(config.snapshot_format),
                        &deck_sanitized,
                        ep,
                        seq_num,
                    ),
                    |name| format!("<img src=\"{name}\">"),
                    &mut media_map,
                    &mut media_files,
                    &mut media_idx,
                ));
            } else {
                fields.push(String::new());
            }
        }
        if of.include_video {
            if config.generate_video_clips {
                fields.push(collect_media_field(
                    media_dir,
                    media_filename(
                        MediaKind::Video(video_clip_extension(&config.video_codec)),
                        &deck_sanitized,
                        ep,
                        seq_num,
                    ),
                    |name| format!("[sound:{name}]"),
                    &mut media_map,
                    &mut media_files,
                    &mut media_idx,
                ));
            } else {
                fields.push(String::new());
            }
        }
        if of.include_tag {
            fields.push(format!("{}_{:03}", deck_tag_escaped, ep));
        }
        if of.include_sequence {
            fields.push(format!("{:03}_{:04}_{}", ep, seq_num, start_ts));
        }
        if of.include_reading {
            fields.push(String::new());
        }
        if of.include_notes {
            fields.push(String::new());
        }
        if fields.is_empty() {
            fields.push(String::new());
        }

        for field in &mut fields {
            if field.contains('\x1f') {
                *field = field.replace('\x1f', " ");
            }
        }
        let fields_joined = fields.join("\x1f");
        let sort_field = fields[0].clone();
        let digest = sha1_smol::Sha1::from(sort_field.as_str()).digest().bytes();
        let checksum = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]) as i64;
        notes.push(NoteRecord {
            note_id,
            card_id,
            deck_id,
            model_id,
            timestamp,
            due: seq as i64 + 1,
            guid: apkg_guid(note_id, deck_id, seq),
            fields: fields_joined,
            sort_field,
            checksum,
        });
    }

    database::write_database(
        &db_path,
        &CollectionMetadata {
            timestamp,
            conf: &conf_json,
            models: &models_json,
            decks: &decks_json,
            dconf: &dconf_json,
        },
        notes,
    )?;

    // If auto font and font embedding are enabled, and the downloaded font is available in cache, embed it
    if config.auto_card_font
        && config.embed_card_font
        && let Some(target_lang) = config.target_language.as_deref()
        && let Some((entry, font_path)) = crate::fonts::get_downloaded_font_for_lang(target_lang)
    {
        media_map.insert(media_idx.to_string(), entry.filename.to_string());
        media_files.push((media_idx.to_string(), font_path));
    }

    let media_json_path = tmp_dir.path().join("media");
    std::fs::write(
        &media_json_path,
        serde_json::to_string(&media_map).unwrap_or_else(|_| "{}".to_string()),
    )
    .map_err(|e| format!("Cannot write media JSON: {e}"))?;

    package::write_apkg_archive(output_path, &db_path, &media_json_path, &media_files)
}

macro_rules! anki_tag_script {
    () => {
        r#"
<script>
try {
    var container = document.getElementById('tags-container');
    container.innerHTML = '';
    try {
        var rawString = document.getElementById('timestamp-source').innerText;
        if (rawString && rawString.includes('_') && rawString.includes('.')) {
            var fullTimestamp = rawString.split('_').pop();
            var parts = fullTimestamp.split('.');
            var formattedTimestamp = parts.slice(0, 3).join(':');
            var ts_pill = document.createElement('span');
            ts_pill.className = 'tag-pill';
            ts_pill.textContent = formattedTimestamp;
            container.appendChild(ts_pill);
        }
    } catch (e_ts) {}
    try {
        var rawTags = document.getElementById('tags-source').innerText;
        var tags = rawTags.trim().split(' ').filter(tag => tag.length > 0);
        tags.forEach(function(tag) {
            var pill = document.createElement('span');
            pill.className = 'tag-pill';
            pill.textContent = tag;
            container.appendChild(pill);
        });
    } catch (e_tags) {}
} catch (e) {}
</script>
"#
    };
}

pub(crate) const ANKI_FRONT_TEMPLATE: &str = concat!(
    include_str!("../assets/anki/front.html"),
    anki_tag_script!()
);

pub(crate) const ANKI_BACK_TEMPLATE: &str =
    concat!(include_str!("../assets/anki/back.html"), anki_tag_script!());

/// Shared with the GUI default through the canonical stylesheet asset.
pub(crate) const ANKI_CARD_STYLING: &str = include_str!("../assets/anki/card.css");

#[cfg(test)]
mod tests {
    use super::*;

    fn sub(text: &str) -> SubEntry {
        SubEntry {
            id: 1,
            start_ms: 1000,
            end_ms: 2000,
            text: text.into(),
            actor: None,
            style: None,
            active: true,
        }
    }

    fn line(i: usize, a: &str, b: Option<&str>) -> MatchedLine {
        MatchedLine {
            index: i,
            subs1: sub(a),
            subs2: b.map(sub),
            active: true,
            excluded_by: None,
            leading_context: vec![],
            trailing_context: vec![],
        }
    }

    fn base_config(deck: &str, note_type: &str, output_fields: OutputFields) -> FlashcardConfig {
        FlashcardConfig {
            deck_name: deck.into(),
            export_format: Some("apkg".into()),
            note_type_name: Some(note_type.into()),
            output_fields,
            ..FlashcardConfig::default()
        }
    }

    #[test]
    fn archive_failure_preserves_existing_package_and_cleans_temporary() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("deck.apkg");
        let media = dir.path().join("media");
        std::fs::create_dir(&media).unwrap();
        let mut cfg = base_config("Atomic", "Basic", OutputFields::default());
        cfg.generate_audio = true;
        cfg.output_fields.include_audio = true;
        // A directory in place of an audio file fails during archive streaming,
        // after the collection and manifest have already been written.
        let filename = media_filename(
            MediaKind::Audio(cfg.audio_format),
            "Atomic",
            cfg.episode_number,
            1,
        );
        std::fs::create_dir(media.join(filename)).unwrap();
        std::fs::write(&output, b"previous valid package").unwrap();
        assert!(generate_apkg(&[line(0, "Hello", None)], &cfg, &media, &output).is_err());
        assert_eq!(std::fs::read(&output).unwrap(), b"previous valid package");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn series_merge_remaps_note_ids_and_preserves_both_episodes() {
        let temp = tempfile::tempdir().unwrap();
        let a = temp.path().join("a.apkg");
        let b = temp.path().join("b.apkg");
        let output = temp.path().join("merged.apkg");
        let media = temp.path().join("media");
        std::fs::create_dir(&media).unwrap();
        let fields = OutputFields {
            include_audio: false,
            include_snapshot: false,
            ..OutputFields::default()
        };
        let mut cfg = base_config("Series", "Basic", fields);
        generate_apkg(&[line(0, "First episode", None)], &cfg, &media, &a).unwrap();
        cfg.episode_number = 2;
        generate_apkg(&[line(0, "Second episode", None)], &cfg, &media, &b).unwrap();
        crate::merge_apkg(&[a, b], &output).unwrap();
        assert_eq!(read_model(&output).2, 2);
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&output).unwrap()).unwrap();
        let db = temp.path().join("verify.sqlite");
        std::io::copy(
            &mut archive.by_name("collection.anki2").unwrap(),
            &mut std::fs::File::create(&db).unwrap(),
        )
        .unwrap();
        let conn = rusqlite::Connection::open(db).unwrap();
        let dangling: i64 = conn.query_row("SELECT count(*) FROM cards LEFT JOIN notes ON cards.nid=notes.id WHERE notes.id IS NULL", [], |row| row.get(0)).unwrap();
        assert_eq!(dangling, 0);
        let count: i64 = conn
            .query_row("SELECT count(distinct guid) FROM notes", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 2);
    }

    fn read_model(path: &Path) -> (String, Vec<String>, i64) {
        let file = std::fs::File::open(path).unwrap();
        let mut zip = zip::ZipArchive::new(file).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("collection.anki2");
        {
            let mut entry = zip.by_name("collection.anki2").unwrap();
            let mut out = std::fs::File::create(&db_path).unwrap();
            std::io::copy(&mut entry, &mut out).unwrap();
        }
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        let models: String = conn
            .query_row("SELECT models FROM col WHERE id = 1", [], |r| r.get(0))
            .unwrap();
        let notes: i64 = conn
            .query_row("SELECT COUNT(*) FROM notes", [], |r| r.get(0))
            .unwrap();
        let v: serde_json::Value = serde_json::from_str(&models).unwrap();
        let (mid, model) = v.as_object().unwrap().iter().next().unwrap();
        let names = model["flds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["name"].as_str().unwrap().to_string())
            .collect();
        (mid.clone(), names, notes)
    }

    /// The stylesheet Anki will actually apply, straight out of the deck file.
    fn read_model_css(path: &Path) -> String {
        let file = std::fs::File::open(path).unwrap();
        let mut zip = zip::ZipArchive::new(file).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("collection.anki2");
        {
            let mut entry = zip.by_name("collection.anki2").unwrap();
            let mut out = std::fs::File::create(&db_path).unwrap();
            std::io::copy(&mut entry, &mut out).unwrap();
        }
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        let models: String = conn
            .query_row("SELECT models FROM col WHERE id = 1", [], |r| r.get(0))
            .unwrap();
        let v: serde_json::Value = serde_json::from_str(&models).unwrap();
        let (_, model) = v.as_object().unwrap().iter().next().unwrap();
        model["css"].as_str().unwrap().to_string()
    }

    const CANONICAL: [&str; 9] = [
        "Expression",
        "Meaning",
        "Audio",
        "Snapshot",
        "Video",
        "Tags",
        "SequenceMarker",
        "Reading",
        "Notes",
    ];

    fn all_fields() -> OutputFields {
        OutputFields {
            include_subs1: true,
            include_subs2: true,
            include_audio: true,
            include_snapshot: true,
            include_video: true,
            include_tag: true,
            include_sequence: true,
            include_reading: true,
            include_notes: true,
        }
    }

    /// fonts.rs has unit tests for the stack itself, but nothing checked that
    /// the block survives into the deck a user actually opens -- and the GUI
    /// path routes around the default stylesheet via `card_css`, so the two
    /// entry points have to be proven separately.
    #[test]
    fn target_language_font_reaches_the_exported_model_css() {
        let tmp = tempfile::tempdir().unwrap();
        let media = tmp.path().join("media");
        std::fs::create_dir_all(&media).unwrap();
        let lines = vec![line(
            0,
            "可以称呼她张女士",
            Some("You can call her Ms. Zhang"),
        )];

        // Left: what the GUI sends. Right: the CLI fallback to ANKI_CARD_STYLING.
        let card_css_variants = [Some(ANKI_CARD_STYLING.to_string()), None];

        for (i, card_css) in card_css_variants.into_iter().enumerate() {
            let path = tmp.path().join(format!("zh{i}.apkg"));
            let config = FlashcardConfig {
                target_language: Some("zh".into()),
                auto_card_font: true,
                card_css: card_css.clone(),
                ..base_config("Deck", "Zh_Vesta", all_fields())
            };
            generate_apkg(&lines, &config, &media, &path).unwrap();

            let css = read_model_css(&path);
            assert!(
                css.contains("--vesta-target-font"),
                "variant {i}: the font variable never reached the model CSS"
            );
            assert!(
                css.contains("Noto Sans CJK SC"),
                "variant {i}: Chinese deck got no Chinese font stack: {css}"
            );
        }

        // Opting out must leave the user's stylesheet untouched.
        let off = tmp.path().join("off.apkg");
        let config = FlashcardConfig {
            target_language: Some("zh".into()),
            auto_card_font: false,
            ..base_config("Deck", "Zh_Vesta", all_fields())
        };
        generate_apkg(&lines, &config, &media, &off).unwrap();
        assert!(
            !read_model_css(&off).contains("Noto Sans CJK SC"),
            "auto_card_font=false still injected a font stack"
        );
    }

    #[test]
    fn same_note_type_merges_across_decks() {
        let tmp = tempfile::tempdir().unwrap();
        let media = tmp.path().join("media");
        std::fs::create_dir_all(&media).unwrap();
        let lines = vec![line(0, "Hello", Some("Ciao")), line(1, "World", None)];

        let a = tmp.path().join("a.apkg");
        let b = tmp.path().join("b.apkg");
        generate_apkg(
            &lines,
            &base_config("Friends S01E01", "English_Vesta", all_fields()),
            &media,
            &a,
        )
        .unwrap();
        generate_apkg(
            &lines,
            &base_config("Friends S01E02", "English_Vesta", all_fields()),
            &media,
            &b,
        )
        .unwrap();

        let (mid_a, fields_a, notes_a) = read_model(&a);
        let (mid_b, fields_b, notes_b) = read_model(&b);

        assert_eq!(
            fields_a, CANONICAL,
            "predefined schema is the canonical 9 fields"
        );
        assert_eq!(fields_b, fields_a, "same note type ⇒ identical schema");
        assert_eq!(mid_a, mid_b, "same note type name ⇒ same model id");
        assert_eq!(
            (notes_a, notes_b),
            (2, 2),
            "both notes must still be written"
        );
    }

    #[test]
    fn disabled_fields_shrink_the_schema() {
        let tmp = tempfile::tempdir().unwrap();
        let media = tmp.path().join("media");
        std::fs::create_dir_all(&media).unwrap();
        let lines = vec![line(0, "Hello", Some("Ciao"))];

        let reduced = OutputFields {
            include_subs1: true,
            include_subs2: true,
            include_reading: true,
            include_audio: false,
            include_snapshot: false,
            include_video: false,
            include_tag: false,
            include_sequence: false,
            include_notes: false,
        };

        let path = tmp.path().join("c.apkg");
        generate_apkg(
            &lines,
            &base_config("Deck", "Minimal_Vesta", reduced),
            &media,
            &path,
        )
        .unwrap();

        let (_, fields, notes) = read_model(&path);
        assert_eq!(
            fields,
            vec!["Expression", "Meaning", "Reading"],
            "schema must be exactly the enabled fields, in canonical order"
        );
        assert_eq!(notes, 1);
    }

    #[test]
    fn different_note_type_names_get_different_model_ids() {
        let tmp = tempfile::tempdir().unwrap();
        let media = tmp.path().join("media");
        std::fs::create_dir_all(&media).unwrap();
        let lines = vec![line(0, "Hello", Some("Ciao"))];

        let a = tmp.path().join("a.apkg");
        let b = tmp.path().join("b.apkg");
        generate_apkg(
            &lines,
            &base_config("Deck", "English_Vesta", all_fields()),
            &media,
            &a,
        )
        .unwrap();
        generate_apkg(
            &lines,
            &base_config("Deck", "German_Vesta", all_fields()),
            &media,
            &b,
        )
        .unwrap();

        let (mid_a, _, _) = read_model(&a);
        let (mid_b, _, _) = read_model(&b);
        assert_ne!(
            mid_a, mid_b,
            "distinct note type names must not share a model id"
        );
    }

    #[test]
    fn consecutive_exports_above_1000_cards_keep_distinct_ids_and_escape_field_separator() {
        let tmp = tempfile::tempdir().unwrap();
        let media = tmp.path().join("media");
        std::fs::create_dir_all(&media).unwrap();
        let lines_a: Vec<_> = (0..1505)
            .map(|i| line(i, &format!("A\x1fLine {i}"), Some("Meaning")))
            .collect();
        let lines_b = vec![line(0, "B\x1fLine", Some("Meaning"))];

        let apkg_a = tmp.path().join("a.apkg");
        let apkg_b = tmp.path().join("b.apkg");
        generate_apkg(
            &lines_a,
            &base_config("DeckA", "Shared_Vesta", all_fields()),
            &media,
            &apkg_a,
        )
        .unwrap();
        generate_apkg(
            &lines_b,
            &base_config("DeckB", "Shared_Vesta", all_fields()),
            &media,
            &apkg_b,
        )
        .unwrap();

        let extract_ids_and_flds = |apkg: &Path| -> (Vec<(i64, String)>, Vec<String>) {
            let mut zip = zip::ZipArchive::new(std::fs::File::open(apkg).unwrap()).unwrap();
            let db = tmp.path().join(format!(
                "{}.sqlite",
                apkg.file_stem().unwrap().to_string_lossy()
            ));
            std::io::copy(
                &mut zip.by_name("collection.anki2").unwrap(),
                &mut std::fs::File::create(&db).unwrap(),
            )
            .unwrap();
            let conn = rusqlite::Connection::open(db).unwrap();
            let mut stmt = conn.prepare("SELECT id, guid, flds FROM notes").unwrap();
            stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .unwrap()
            .map(|r| r.unwrap())
            .fold(
                (Vec::new(), Vec::new()),
                |(mut ids, mut flds), (id, guid, fld)| {
                    ids.push((id, guid));
                    flds.push(fld);
                    (ids, flds)
                },
            )
        };

        let (ids_a, flds_a) = extract_ids_and_flds(&apkg_a);
        let (ids_b, flds_b) = extract_ids_and_flds(&apkg_b);
        let set_a: std::collections::HashSet<_> = ids_a.iter().map(|(id, _)| *id).collect();
        let guids_a: std::collections::HashSet<_> = ids_a.iter().map(|(_, g)| g.clone()).collect();
        assert_eq!(set_a.len(), 1505);
        assert_eq!(guids_a.len(), 1505);
        for (id, guid) in &ids_b {
            assert!(!set_a.contains(id), "note_id collision: {id}");
            assert!(!guids_a.contains(guid), "guid collision: {guid}");
        }
        // Only the 8 field delimiters per 9-field note may be '\x1f'
        assert!(flds_a[0].matches('\x1f').count() == 8);
        assert!(flds_b[0].matches('\x1f').count() == 8);
    }

    #[test]
    fn exported_apkg_models_respect_dictionary_lookup_and_language_font_stacks() {
        let tmp = tempfile::tempdir().unwrap();
        let media = tmp.path().join("media");
        std::fs::create_dir_all(&media).unwrap();
        let lines = vec![line(0, "こんにちは", Some("Hello"))];

        let read_models_json = |apkg: &Path| -> serde_json::Value {
            let mut zip = zip::ZipArchive::new(std::fs::File::open(apkg).unwrap()).unwrap();
            let db_path = tmp.path().join(format!(
                "{}.sqlite",
                apkg.file_stem().unwrap().to_string_lossy()
            ));
            std::io::copy(
                &mut zip.by_name("collection.anki2").unwrap(),
                &mut std::fs::File::create(&db_path).unwrap(),
            )
            .unwrap();
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            let models: String = conn
                .query_row("SELECT models FROM col WHERE id = 1", [], |r| r.get(0))
                .unwrap();
            serde_json::from_str(&models).unwrap()
        };

        let cases = [
            ("ja", true, "Noto Sans CJK JP"),
            ("zh-TW", true, "Noto Sans CJK TC"),
            ("ar", true, "Noto Naskh Arabic"),
            ("en", false, r#""Noto Sans", -apple-system"#),
        ];

        for (idx, (lang, dict_enabled, expected_font)) in cases.iter().enumerate() {
            let apkg = tmp.path().join(format!("deck_{idx}.apkg"));
            let config = FlashcardConfig {
                target_language: Some((*lang).into()),
                dictionary_lookup: *dict_enabled,
                auto_card_font: true,
                embed_card_font: false,
                ..base_config("Deck", &format!("Lang_{idx}"), all_fields())
            };
            generate_apkg(&lines, &config, &media, &apkg).unwrap();

            let models = read_models_json(&apkg);
            let (_, model) = models.as_object().unwrap().iter().next().unwrap();
            let css = model["css"].as_str().unwrap();
            assert!(
                css.contains(expected_font),
                "expected font stack '{expected_font}' for {lang}, got: {css}"
            );
            for side in ["qfmt", "afmt"] {
                let template = model["tmpls"][0][side].as_str().unwrap();
                if *dict_enabled {
                    assert!(template.contains("vestaDictionary"));
                    assert!(template.contains(&format!("var language = \"{lang}\"")));
                } else {
                    assert!(!template.contains("vestaDictionary"));
                }
            }
        }
    }

    #[test]
    fn apkg_note_and_card_ids_use_epoch_milliseconds() {
        let tmp = tempfile::tempdir().unwrap();
        let media = tmp.path().join("media");
        std::fs::create_dir_all(&media).unwrap();
        let apkg = tmp.path().join("ids.apkg");
        let cfg = base_config("EpochCheck", "Basic", OutputFields::default());
        generate_apkg(&[line(0, "Hello", None)], &cfg, &media, &apkg).unwrap();

        let mut zip = zip::ZipArchive::new(std::fs::File::open(&apkg).unwrap()).unwrap();
        let db = tmp.path().join("ids.sqlite");
        std::io::copy(
            &mut zip.by_name("collection.anki2").unwrap(),
            &mut std::fs::File::create(&db).unwrap(),
        )
        .unwrap();
        let conn = rusqlite::Connection::open(&db).unwrap();
        let (nid, cid): (i64, i64) = conn
            .query_row(
                "SELECT notes.id, cards.id FROM notes JOIN cards ON cards.nid = notes.id",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(nid, cid);
        assert!(nid >= 1_700_000_000_000, "ID {nid} below epoch-ms floor");
        assert!(nid < 4_102_444_800_000, "ID {nid} exceeds year 2100 in ms");
        assert!(nid < 10_000_000_000_000 * 10);
    }

    #[test]
    fn apkg_escapes_html_in_subtitles_while_preserving_context_markup() {
        let tmp = tempfile::tempdir().unwrap();
        let media = tmp.path().join("media");
        std::fs::create_dir_all(&media).unwrap();
        let apkg = tmp.path().join("xss.apkg");
        let lines = vec![
            line(0, "Prev & <b1>", Some("N0 & <n0>")),
            MatchedLine {
                index: 1,
                subs1: sub("<script>alert(1)</script> & x < 5 > 3\nNext line"),
                subs2: Some(sub("Meaning <img src=x> & ok")),
                active: true,
                excluded_by: None,
                leading_context: vec![0],
                trailing_context: vec![2],
            },
            line(2, "After > 0", Some("N2")),
        ];
        let mut cfg = base_config("XSS", "Basic", OutputFields::default());
        cfg.output_fields.include_subs1 = true;
        cfg.output_fields.include_subs2 = true;
        // Mark only line 1 active so only one note is exported with context from 0 and 2.
        let mut active_lines = lines;
        active_lines[0].active = false;
        active_lines[2].active = false;
        generate_apkg(&active_lines, &cfg, &media, &apkg).unwrap();

        let mut zip = zip::ZipArchive::new(std::fs::File::open(&apkg).unwrap()).unwrap();
        let db = tmp.path().join("xss.sqlite");
        std::io::copy(
            &mut zip.by_name("collection.anki2").unwrap(),
            &mut std::fs::File::create(&db).unwrap(),
        )
        .unwrap();
        let conn = rusqlite::Connection::open(&db).unwrap();
        let flds: String = conn
            .query_row("SELECT flds FROM notes", [], |r| r.get(0))
            .unwrap();
        let parts: Vec<&str> = flds.split('\x1f').collect();
        assert_eq!(
            parts[0],
            "<span class=\"context\">Prev &amp; &lt;b1&gt;</span><br>&lt;script&gt;alert(1)&lt;/script&gt; &amp; x &lt; 5 &gt; 3<br>Next line<br><span class=\"context\">After &gt; 0</span>"
        );
        assert_eq!(
            parts[1],
            "<span class=\"context\">N0 &amp; &lt;n0&gt;</span><br>Meaning &lt;img src=x&gt; &amp; ok<br><span class=\"context\">N2</span>"
        );
        assert!(!flds.contains("<script>"));
        assert!(!flds.contains("<img src=x>"));
    }

    #[test]
    fn apkg_skips_orphaned_media_when_output_fields_disabled() {
        let tmp = tempfile::tempdir().unwrap();
        let media = tmp.path().join("media");
        std::fs::create_dir_all(&media).unwrap();
        let mut cfg = base_config("OrphanCheck", "Basic", OutputFields::default());
        cfg.generate_audio = true;
        cfg.output_fields.include_audio = false;
        let filename = media_filename(
            MediaKind::Audio(cfg.audio_format),
            "OrphanCheck",
            cfg.episode_number,
            1,
        );
        std::fs::write(media.join(filename), b"unused audio").unwrap();
        let apkg = tmp.path().join("no_orphan.apkg");
        generate_apkg(&[line(0, "Hello", None)], &cfg, &media, &apkg).unwrap();

        let mut zip = zip::ZipArchive::new(std::fs::File::open(&apkg).unwrap()).unwrap();
        let manifest: std::collections::HashMap<String, String> =
            serde_json::from_reader(zip.by_name("media").unwrap()).unwrap();
        assert!(manifest.is_empty());
        assert!(zip.by_name("0").is_err());
    }

    #[test]
    fn apkg_empty_deck_name_uses_non_empty_fallback() {
        let tmp = tempfile::tempdir().unwrap();
        let media = tmp.path().join("media");
        std::fs::create_dir_all(&media).unwrap();
        let apkg = tmp.path().join("empty_deck.apkg");
        let cfg = base_config("   ", "Basic", OutputFields::default());
        generate_apkg(&[line(0, "Hello", None)], &cfg, &media, &apkg).unwrap();

        let mut zip = zip::ZipArchive::new(std::fs::File::open(&apkg).unwrap()).unwrap();
        let db = tmp.path().join("empty_deck.sqlite");
        std::io::copy(
            &mut zip.by_name("collection.anki2").unwrap(),
            &mut std::fs::File::create(&db).unwrap(),
        )
        .unwrap();
        let conn = rusqlite::Connection::open(&db).unwrap();
        let decks: String = conn
            .query_row("SELECT decks FROM col WHERE id = 1", [], |r| r.get(0))
            .unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&decks).unwrap();
        let (_, deck) = parsed.as_object().unwrap().iter().next().unwrap();
        assert_eq!(deck["name"].as_str().unwrap(), "Vesta");
    }
}
