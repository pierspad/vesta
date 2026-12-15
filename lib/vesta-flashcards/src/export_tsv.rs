use super::media::{MediaKind, media_filename, ms_to_ffmpeg_ts, video_clip_extension};
use super::types::*;

use std::fmt::Write;

pub(crate) fn render_text_with_context<'a, F>(
    main_text: &str,
    line: &MatchedLine,
    all_lines: &'a [MatchedLine],
    get_text: F,
    span_attr: &str,
    replace_tabs: bool,
    escape_html: bool,
) -> String
where
    F: Fn(&'a MatchedLine) -> Option<&'a str>,
{
    let has_leading = !line.leading_context.is_empty();
    let has_trailing = !line.trailing_context.is_empty();

    let needs_escape = main_text.contains('\n')
        || (replace_tabs && (main_text.contains('\t') || main_text.contains('\r')))
        || (escape_html
            && (main_text.contains('&')
                || main_text.contains('<')
                || main_text.contains('>')
                || main_text.contains('\r')));

    if !has_leading && !has_trailing && !needs_escape {
        return main_text.to_string();
    }

    let mut result = String::with_capacity(main_text.len() + 128);

    let push_escaped = |target: &mut String, s: &str| {
        let mut chars = s.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '\r' if replace_tabs || escape_html => {
                    if chars.peek() != Some(&'\n') && replace_tabs {
                        target.push(' ');
                    }
                }
                '\n' => target.push_str("<br>"),
                '\t' if replace_tabs => target.push(' '),
                '&' if escape_html => target.push_str("&amp;"),
                '<' if escape_html => target.push_str("&lt;"),
                '>' if escape_html => target.push_str("&gt;"),
                _ => target.push(ch),
            }
        }
    };

    for &ctx_idx in &line.leading_context {
        if let Some(ctx_line) = all_lines.get(ctx_idx)
            && let Some(ctx_text) = get_text(ctx_line)
        {
            let _ = write!(result, "<span {span_attr}>");
            push_escaped(&mut result, ctx_text);
            result.push_str("</span><br>");
        }
    }

    push_escaped(&mut result, main_text);

    for &ctx_idx in &line.trailing_context {
        if let Some(ctx_line) = all_lines.get(ctx_idx)
            && let Some(ctx_text) = get_text(ctx_line)
        {
            let _ = write!(result, "<br><span {span_attr}>");
            push_escaped(&mut result, ctx_text);
            result.push_str("</span>");
        }
    }

    result
}

#[inline]
fn append_field(tsv: &mut String, first: &mut bool, val: &str) {
    if !*first {
        tsv.push('\t');
    }
    tsv.push_str(val);
    *first = false;
}

#[inline]
fn sanitize_tsv_tag(deck_name: &str) -> String {
    deck_name
        .chars()
        .map(|c| match c {
            '\t' | '\r' | '\n' => ' ',
            _ => c,
        })
        .collect()
}

#[inline]
fn media_exists_for_tsv(dir: &str, filename: &str) -> bool {
    dir.is_empty() || std::path::Path::new(dir).join(filename).is_file()
}

pub(crate) fn generate_tsv(
    lines: &[MatchedLine],
    config: &FlashcardConfig,
    audio_dir: &str,
    snapshot_dir: &str,
    video_dir: &str,
) -> String {
    let active_count = lines.iter().filter(|l| l.active).count();
    let mut tsv = String::with_capacity(active_count * 200);

    let sanitized_deck = sanitize_filename(&config.deck_name);
    let safe_deck_tag = if config.deck_name.trim().is_empty() {
        "Vesta".to_string()
    } else {
        sanitize_tsv_tag(&config.deck_name)
    };
    let ep = config.episode_number;
    let video_ext = video_clip_extension(&config.video_codec);
    let of = &config.output_fields;

    for (seq, line) in lines.iter().filter(|l| l.active).enumerate() {
        let seq_num = seq + 1;
        let start_ts = ms_to_ffmpeg_ts(line.subs1.start_ms);
        let mut first = true;

        if of.include_subs1 {
            let rendered = render_text_with_context(
                &line.subs1.text,
                line,
                lines,
                |m| Some(m.subs1.text.as_str()),
                "style=\"color:gray\"",
                true,
                false,
            );
            append_field(&mut tsv, &mut first, &rendered);
        }

        if of.include_subs2 {
            let rendered = match &line.subs2 {
                Some(s2) => render_text_with_context(
                    &s2.text,
                    line,
                    lines,
                    |m| m.subs2.as_ref().map(|s| s.text.as_str()),
                    "style=\"color:gray\"",
                    true,
                    false,
                ),
                None => String::new(),
            };
            append_field(&mut tsv, &mut first, &rendered);
        }

        if of.include_audio {
            if config.generate_audio {
                let filename = media_filename(
                    MediaKind::Audio(config.audio_format),
                    &sanitized_deck,
                    ep,
                    seq_num,
                );
                if media_exists_for_tsv(audio_dir, &filename) {
                    if !first {
                        tsv.push('\t');
                    }
                    let _ = write!(tsv, "[sound:{filename}]");
                    first = false;
                } else {
                    append_field(&mut tsv, &mut first, "");
                }
            } else {
                append_field(&mut tsv, &mut first, "");
            }
        }

        if of.include_snapshot {
            if config.generate_snapshots {
                let filename = media_filename(
                    MediaKind::Snapshot(config.snapshot_format),
                    &sanitized_deck,
                    ep,
                    seq_num,
                );
                if media_exists_for_tsv(snapshot_dir, &filename) {
                    if !first {
                        tsv.push('\t');
                    }
                    let _ = write!(tsv, "<img src=\"{filename}\">");
                    first = false;
                } else {
                    append_field(&mut tsv, &mut first, "");
                }
            } else {
                append_field(&mut tsv, &mut first, "");
            }
        }

        if of.include_video {
            if config.generate_video_clips {
                let filename =
                    media_filename(MediaKind::Video(video_ext), &sanitized_deck, ep, seq_num);
                if media_exists_for_tsv(video_dir, &filename) {
                    if !first {
                        tsv.push('\t');
                    }
                    let _ = write!(tsv, "[sound:{filename}]");
                    first = false;
                } else {
                    append_field(&mut tsv, &mut first, "");
                }
            } else {
                append_field(&mut tsv, &mut first, "");
            }
        }

        if of.include_tag {
            if !first {
                tsv.push('\t');
            }
            let _ = write!(tsv, "{safe_deck_tag}_{ep:03}");
            first = false;
        }

        if of.include_sequence {
            if !first {
                tsv.push('\t');
            }
            let _ = write!(tsv, "{ep:03}_{seq_num:04}_{start_ts}");
            first = false;
        }

        if of.include_reading {
            append_field(&mut tsv, &mut first, "");
        }

        if of.include_notes {
            append_field(&mut tsv, &mut first, "");
        }

        tsv.push('\n');
    }

    tsv
}

pub(crate) fn sanitize_filename(name: &str) -> String {
    if name.trim().is_empty() {
        return "Vesta".to_string();
    }
    let mut sanitized: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.starts_with('-') {
        let trimmed = sanitized.trim_start_matches('-');
        let dashes = sanitized.len() - trimmed.len();
        sanitized = format!("{}{}", "_".repeat(dashes), trimmed);
    }
    let upper = sanitized.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    ) {
        sanitized.insert(0, '_');
    }
    sanitized
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_with_context(
        idx: usize,
        text: &str,
        leading: Vec<usize>,
        trailing: Vec<usize>,
    ) -> MatchedLine {
        MatchedLine {
            index: idx,
            subs1: SubEntry {
                id: idx as u32 + 1,
                start_ms: 0,
                end_ms: 1000,
                text: text.to_string(),
                actor: None,
                style: None,
                active: true,
            },
            subs2: None,
            active: true,
            excluded_by: None,
            leading_context: leading,
            trailing_context: trailing,
        }
    }

    #[test]
    fn snapshot_and_video_are_exported_as_separate_fields() {
        let mut config = FlashcardConfig {
            deck_name: "Media test".into(),
            generate_snapshots: true,
            generate_video_clips: true,
            ..FlashcardConfig::default()
        };
        config.output_fields.include_snapshot = true;
        config.output_fields.include_video = true;
        let rows = generate_tsv(
            &[line_with_context(0, "Dialogue", vec![], vec![])],
            &config,
            "",
            "",
            "",
        );
        let fields: Vec<_> = rows.trim_end_matches('\n').split('\t').collect();
        assert_eq!(
            fields
                .iter()
                .filter(|field| field.starts_with("<img src="))
                .count(),
            1
        );
        assert_eq!(
            fields
                .iter()
                .filter(|field| field.starts_with("[sound:")
                    && (field.ends_with(".mp4]") || field.ends_with(".avi]")))
                .count(),
            1
        );
        config.generate_video_clips = false;
        let snapshot_only = generate_tsv(
            &[line_with_context(0, "Dialogue", vec![], vec![])],
            &config,
            "",
            "",
            "",
        );
        assert_eq!(
            snapshot_only.trim_end_matches('\n').split('\t').count(),
            fields.len()
        );
        assert!(!snapshot_only.contains(".mp4]"));
        assert!(!snapshot_only.contains(".avi]"));
    }

    #[test]
    fn test_sanitize_filename() {
        assert_eq!(
            sanitize_filename("Deck: Friends / S01E01?"),
            "Deck__Friends___S01E01_"
        );
        assert_eq!(sanitize_filename("valid_name-123"), "valid_name-123");
        assert_eq!(sanitize_filename(""), "Vesta");
        assert_eq!(sanitize_filename("   "), "Vesta");
        assert_eq!(sanitize_filename("-leading"), "_leading");
        assert_eq!(sanitize_filename("--two"), "__two");
        assert_eq!(sanitize_filename("CON"), "_CON");
        assert_eq!(sanitize_filename("nul"), "_nul");
        assert_eq!(sanitize_filename("LPT1"), "_LPT1");
    }

    #[test]
    fn test_render_text_with_context_tabs_and_newlines() {
        let lines = vec![
            line_with_context(0, "Prev line", Vec::new(), Vec::new()),
            line_with_context(1, "Main\tline\r\nwith break & x < 5", vec![0], vec![2]),
            line_with_context(2, "Next line", Vec::new(), Vec::new()),
        ];

        let rendered = render_text_with_context(
            &lines[1].subs1.text,
            &lines[1],
            &lines,
            |m| Some(&m.subs1.text),
            "class=\"ctx\"",
            true, // replace tabs/CR with safe TSV plain text
            false,
        );

        assert!(rendered.contains("<span class=\"ctx\">Prev line</span><br>"));
        assert!(rendered.contains("Main line<br>with break & x < 5"));
        assert!(rendered.contains("<br><span class=\"ctx\">Next line</span>"));
        assert!(!rendered.contains('\r'));
        assert!(!rendered.contains('\t'));
        assert!(!rendered.contains('\n'));
    }

    #[test]
    fn tsv_strips_standalone_cr_and_preserves_plain_text_angle_brackets() {
        let lines = vec![line_with_context(0, "a < b & c > d\re", vec![], vec![])];
        let config = FlashcardConfig {
            deck_name: "".into(),
            ..Default::default()
        };
        let tsv = generate_tsv(&lines, &config, "", "", "");
        let row = tsv.trim_end_matches('\n');
        assert!(!row.contains('\r'));
        assert!(row.starts_with("a < b & c > d e\t"));
        assert!(row.contains("Vesta_001"));
    }

    #[test]
    fn tsv_omits_orphan_media_tags_when_staging_files_absent_and_sanitizes_tag() {
        let staging = tempfile::tempdir().unwrap();
        let media_dir = staging.path().to_string_lossy().to_string();
        let lines = vec![line_with_context(1, "Ciao", Vec::new(), Vec::new())];
        let mut config = FlashcardConfig {
            deck_name: "My\tDeck\nLine".to_string(),
            episode_number: 2,
            generate_audio: true,
            generate_snapshots: true,
            generate_video_clips: true,
            ..Default::default()
        };
        config.output_fields.include_audio = true;
        config.output_fields.include_snapshot = true;
        config.output_fields.include_video = true;

        // No files in media_dir -> no [sound:...] or <img ...> tags emitted
        let tsv_empty = generate_tsv(&lines, &config, &media_dir, &media_dir, &media_dir);
        let row = tsv_empty.trim_end_matches('\n');
        assert_eq!(tsv_empty.lines().count(), 1);
        assert!(!row.contains("[sound:"));
        assert!(!row.contains("<img "));
        assert!(row.contains("My Deck Line_002"));

        // Create only audio clip -> only audio tag emitted
        let sanitized = sanitize_filename(&config.deck_name);
        let audio_file = media_filename(MediaKind::Audio(config.audio_format), &sanitized, 2, 1);
        std::fs::write(staging.path().join(&audio_file), b"fake").unwrap();

        let tsv_with_audio = generate_tsv(&lines, &config, &media_dir, &media_dir, &media_dir);
        assert!(tsv_with_audio.contains(&format!("[sound:{audio_file}]")));
        assert!(!tsv_with_audio.contains("<img "));
    }
}
