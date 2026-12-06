use anyhow::{Context as _, Result};
use std::path::Path;

use super::types::*;

pub(crate) fn detect_format(path: &str) -> &'static str {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "srt" => "srt",
        "ass" | "ssa" => "ass",
        "vtt" | "webvtt" => "vtt",
        "lrc" => "lrc",
        _ => "srt",
    }
}

/// Parse SRT file into SubEntry vec
pub(crate) fn parse_srt(content: &str) -> Result<Vec<SubEntry>> {
    let mut entries = Vec::new();
    let trimmed = content.trim_start_matches('\u{feff}');
    let mut current_block_lines: Vec<&str> = Vec::with_capacity(4);

    for line in trimmed.lines() {
        let line_trimmed = line.trim();
        if line_trimmed.is_empty() {
            if !current_block_lines.is_empty() {
                if let Some(entry) = parse_srt_block(&current_block_lines)? {
                    entries.push(entry);
                }
                current_block_lines.clear();
            }
        } else {
            current_block_lines.push(line);
        }
    }

    if !current_block_lines.is_empty()
        && let Some(entry) = parse_srt_block(&current_block_lines)?
    {
        entries.push(entry);
    }

    entries.sort_by_key(|e| e.start_ms);
    Ok(entries)
}

fn parse_srt_block(lines: &[&str]) -> Result<Option<SubEntry>> {
    if lines.len() < 2 {
        return Ok(None);
    }

    let Ok(id) = lines[0].trim().parse::<u32>() else {
        return Ok(None);
    };

    let timeline = lines[1];
    let Some((start_str, end_str)) = timeline.split_once("-->") else {
        return Ok(None);
    };

    let start_ms = vesta_parser::Timestamp::from_srt_string(start_str.trim())
        .map_err(|e| anyhow::anyhow!("Invalid SRT start timestamp: {}", e))
        .and_then(|t| {
            i64::try_from(t.total_milliseconds()).context("SRT start timestamp overflow")
        })?;
    let end_ms = vesta_parser::Timestamp::from_srt_string(
        end_str.split_whitespace().next().unwrap_or("").trim(),
    )
    .map_err(|e| anyhow::anyhow!("Invalid SRT end timestamp: {}", e))
    .and_then(|t| i64::try_from(t.total_milliseconds()).context("SRT end timestamp overflow"))?;
    anyhow::ensure!(
        end_ms >= start_ms,
        "SRT end timestamp precedes start ({end_ms} < {start_ms})"
    );

    let text = if lines.len() > 2 {
        let mut buf = String::with_capacity(lines.len() * 32);
        for (i, line) in lines[2..].iter().enumerate() {
            if i > 0 {
                buf.push('\n');
            }
            buf.push_str(line);
        }
        let t = buf.trim().to_string();
        if t.is_empty() {
            return Ok(None);
        }
        t
    } else {
        return Ok(None);
    };

    Ok(Some(SubEntry {
        id,
        start_ms,
        end_ms,
        text,
        actor: None,
        style: None,
        active: true,
    }))
}

fn strip_ascii_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

/// Parse ASS/SSA file
pub(crate) fn parse_ass(content: &str) -> Result<Vec<SubEntry>> {
    let content = content.trim_start_matches('\u{feff}');
    let mut entries = Vec::new();
    let mut in_events = false;
    let mut saw_format = false;
    let mut format_fields: Vec<String> = Vec::new();
    let mut start_col = None;
    let mut end_col = None;
    let mut actor_col = None;
    let mut style_col = None;
    let mut text_col = None;
    let mut id_counter: u32 = 1;

    for (line_number, line) in content.lines().enumerate() {
        let line_number = line_number + 1;
        let line = line.trim();

        if line.eq_ignore_ascii_case("[Events]") {
            in_events = true;
            continue;
        }

        if line.starts_with('[') && in_events {
            break; // New section
        }

        if !in_events {
            continue;
        }

        if let Some(fields_str) = strip_ascii_prefix_ci(line, "Format:") {
            format_fields = fields_str
                .split(',')
                .map(|f| f.trim().to_lowercase())
                .collect();
            start_col = format_fields.iter().position(|f| f == "start");
            end_col = format_fields.iter().position(|f| f == "end");
            anyhow::ensure!(
                start_col.is_some() && end_col.is_some(),
                "ASS Format: line on line {line_number} must include Start and End"
            );
            actor_col = format_fields
                .iter()
                .position(|f| f == "name" || f == "actor");
            style_col = format_fields.iter().position(|f| f == "style");
            text_col = format_fields.iter().position(|f| f == "text");
            saw_format = true;
            continue;
        }

        if strip_ascii_prefix_ci(line, "Comment:").is_some() {
            continue;
        }

        if let Some(rest) = strip_ascii_prefix_ci(line, "Dialogue:") {
            anyhow::ensure!(
                saw_format,
                "ASS Dialogue: on line {line_number} appeared before Format: line"
            );
            let data = rest.trim();
            let parts: Vec<&str> = data.splitn(format_fields.len().max(1), ',').collect();

            let get_part = |idx_opt: Option<usize>| -> Option<String> {
                idx_opt
                    .and_then(|i| parts.get(i))
                    .map(|s| s.trim().to_string())
            };

            let start_str = get_part(start_col).unwrap_or_default();
            let end_str = get_part(end_col).unwrap_or_default();
            let actor = get_part(actor_col);
            let style = get_part(style_col);

            // Text is the last field and may contain commas
            let text = if let Some(idx) = text_col {
                if idx < parts.len() {
                    // Rejoin everything from this index forward
                    parts[idx..].join(",").trim().to_string()
                } else {
                    String::new()
                }
            } else {
                parts
                    .last()
                    .map(|s| s.trim().to_string())
                    .unwrap_or_default()
            };

            // Strip ASS formatting tags like {\b1}, {\an8}, etc.
            let text = strip_ass_tags(&text)
                .replace("\\N", "\n")
                .replace("\\n", "\n")
                .replace("\\h", " ");

            if text.trim().is_empty() {
                continue;
            }

            let start_ms = parse_ass_timestamp(&start_str)
                .with_context(|| format!("Invalid ASS start timestamp on line {line_number}"))?;
            let end_ms = parse_ass_timestamp(&end_str)
                .with_context(|| format!("Invalid ASS end timestamp on line {line_number}"))?;
            anyhow::ensure!(
                end_ms >= start_ms,
                "ASS end timestamp precedes start on line {line_number}"
            );

            entries.push(SubEntry {
                id: id_counter,
                start_ms,
                end_ms,
                text: text.trim().to_string(),
                actor,
                style,
                active: true,
            });
            id_counter += 1;
        }
    }

    anyhow::ensure!(saw_format, "Missing Format: line in ASS [Events] section");
    entries.sort_by_key(|e| e.start_ms);
    Ok(entries)
}

pub(crate) fn parse_ass_timestamp(s: &str) -> Result<i64> {
    // Strict format: H:MM:SS.CC (1 or 2 centisecond digits, '.' before centiseconds)
    let (clock, frac) = s
        .split_once('.')
        .context("Missing '.' centisecond separator in ASS timestamp")?;
    let mut clock_parts = clock.split(':');
    let h_str = clock_parts
        .next()
        .context("Missing hours in ASS timestamp")?;
    let m_str = clock_parts
        .next()
        .context("Missing minutes in ASS timestamp")?;
    let s_str = clock_parts
        .next()
        .context("Missing seconds in ASS timestamp")?;
    anyhow::ensure!(
        clock_parts.next().is_none(),
        "Too many ':' components in ASS timestamp"
    );
    anyhow::ensure!(
        !h_str.is_empty()
            && h_str.bytes().all(|b| b.is_ascii_digit())
            && m_str.len() == 2
            && m_str.bytes().all(|b| b.is_ascii_digit())
            && s_str.len() == 2
            && s_str.bytes().all(|b| b.is_ascii_digit())
            && (1..=2).contains(&frac.len())
            && frac.bytes().all(|b| b.is_ascii_digit()),
        "Invalid ASS timestamp component"
    );
    let h: i64 = h_str.parse().context("Invalid ASS hours")?;
    let m: i64 = m_str.parse().context("Invalid ASS minutes")?;
    let sec: i64 = s_str.parse().context("Invalid ASS seconds")?;
    let cs_raw: i64 = frac.parse().context("Invalid ASS centiseconds")?;
    let cs = if frac.len() == 1 { cs_raw * 10 } else { cs_raw };
    anyhow::ensure!(
        h >= 0 && (0..60).contains(&m) && (0..60).contains(&sec) && (0..100).contains(&cs),
        "ASS timestamp component out of range"
    );
    h.checked_mul(3_600_000)
        .and_then(|value| m.checked_mul(60_000).and_then(|m| value.checked_add(m)))
        .and_then(|value| sec.checked_mul(1000).and_then(|s| value.checked_add(s)))
        .and_then(|value| cs.checked_mul(10).and_then(|c| value.checked_add(c)))
        .context("ASS timestamp is too large")
}

pub(crate) fn strip_ass_tags(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("{\\") {
        result.push_str(&rest[..open]);
        let after_open = &rest[open..];
        if let Some(close) = after_open.find('}') {
            rest = &after_open[close + 1..];
        } else {
            result.push_str(after_open);
            return result;
        }
    }
    result.push_str(rest);
    result
}

/// Parse WebVTT file
pub(crate) fn parse_vtt(content: &str) -> Result<Vec<SubEntry>> {
    let mut entries = Vec::new();
    let mut id_counter: u32 = 1;

    let trimmed = content.trim_start_matches('\u{feff}');
    let mut current_block_lines: Vec<&str> = Vec::with_capacity(4);

    for line in trimmed.lines() {
        let line_trimmed = line.trim();
        if line_trimmed.is_empty() {
            if !current_block_lines.is_empty() {
                if let Some(entry) = parse_vtt_block(&current_block_lines, id_counter)? {
                    entries.push(entry);
                    id_counter += 1;
                }
                current_block_lines.clear();
            }
        } else {
            current_block_lines.push(line);
        }
    }

    if !current_block_lines.is_empty()
        && let Some(entry) = parse_vtt_block(&current_block_lines, id_counter)?
    {
        entries.push(entry);
    }

    entries.sort_by_key(|e| e.start_ms);
    Ok(entries)
}

fn matches_vtt_block_keyword(line: &str, keyword: &str) -> bool {
    line.strip_prefix(keyword)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
}

fn unescape_vtt_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp..];
        if let Some(tail) = after.strip_prefix("&amp;") {
            out.push('&');
            rest = tail;
        } else if let Some(tail) = after.strip_prefix("&lt;") {
            out.push('<');
            rest = tail;
        } else if let Some(tail) = after.strip_prefix("&gt;") {
            out.push('>');
            rest = tail;
        } else if let Some(tail) = after.strip_prefix("&nbsp;") {
            out.push(' ');
            rest = tail;
        } else {
            out.push('&');
            rest = &after[1..];
        }
    }
    out.push_str(rest);
    out
}

fn parse_vtt_block(lines: &[&str], id_counter: u32) -> Result<Option<SubEntry>> {
    if lines.is_empty() {
        return Ok(None);
    }

    // Skip WEBVTT header and NOTE / STYLE / REGION blocks
    let first = lines[0].trim_start();
    if first.starts_with("WEBVTT")
        || matches_vtt_block_keyword(first, "NOTE")
        || matches_vtt_block_keyword(first, "STYLE")
        || matches_vtt_block_keyword(first, "REGION")
    {
        return Ok(None);
    }

    let mut timeline_idx = None;
    for (i, line) in lines.iter().enumerate() {
        if line.contains("-->") {
            timeline_idx = Some(i);
            break;
        }
    }

    let Some(t_idx) = timeline_idx else {
        return Ok(None);
    };

    let Some((start_str, end_str)) = lines[t_idx].split_once("-->") else {
        return Ok(None);
    };

    let start_ms = parse_vtt_timestamp(start_str.trim())?;
    let end_ms = parse_vtt_timestamp(end_str.split_whitespace().next().unwrap_or(""))?;
    anyhow::ensure!(
        end_ms >= start_ms,
        "VTT end timestamp precedes start ({end_ms} < {start_ms})"
    );

    let text = if t_idx + 1 < lines.len() {
        let mut buf = String::with_capacity((lines.len() - t_idx) * 32);
        for (i, line) in lines[t_idx + 1..].iter().enumerate() {
            if i > 0 {
                buf.push('\n');
            }
            buf.push_str(line);
        }
        buf.trim().to_string()
    } else {
        String::new()
    };

    let text = unescape_vtt_entities(&strip_vtt_tags(&text))
        .trim()
        .to_string();
    if text.is_empty() {
        return Ok(None);
    }

    Ok(Some(SubEntry {
        id: id_counter,
        start_ms,
        end_ms,
        text,
        actor: None,
        style: None,
        active: true,
    }))
}

pub(crate) fn parse_vtt_timestamp(s: &str) -> Result<i64> {
    let invalid = || anyhow::anyhow!("Invalid VTT timestamp: {}", s);
    let (clock, fraction) = s.split_once('.').ok_or_else(invalid)?;
    let parts: Vec<_> = clock.split(':').collect();
    let (hours, minutes, seconds) = match parts.as_slice() {
        [m, sec] => ("00", *m, *sec),
        [h, m, sec] if h.len() >= 2 => (*h, *m, *sec),
        _ => return Err(invalid()),
    };
    if minutes.len() != 2
        || seconds.len() != 2
        || fraction.len() != 3
        || [hours, minutes, seconds, fraction]
            .iter()
            .any(|part| !part.bytes().all(|c| c.is_ascii_digit()))
    {
        return Err(invalid());
    }
    let h: i64 = hours.parse().map_err(|_| invalid())?;
    let m: i64 = minutes.parse().map_err(|_| invalid())?;
    let sec: i64 = seconds.parse().map_err(|_| invalid())?;
    let ms: i64 = fraction.parse().map_err(|_| invalid())?;
    if m >= 60 || sec >= 60 {
        return Err(invalid());
    }
    h.checked_mul(3_600_000)
        .and_then(|value| value.checked_add(m * 60_000 + sec * 1000 + ms))
        .ok_or_else(invalid)
}

pub(crate) fn strip_vtt_tags(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        result.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        if let Some(close) = after_open.find('>') {
            let inside = &after_open[..close];
            if !inside.contains('<') && !inside.contains('\n') {
                rest = &after_open[close + 1..];
                continue;
            }
        }
        result.push('<');
        rest = after_open;
    }
    result.push_str(rest);
    result.trim().to_string()
}

/// Parse any supported subtitle file
pub fn parse_subtitle_file(path: &str) -> Result<(Vec<SubEntry>, &'static str)> {
    let content = vesta_parser::encoding::read_text_auto(path)
        .context(format!("Cannot read file: {}", path))?;

    let format = detect_format(path);
    let entries = match format {
        "ass" => parse_ass(&content)?,
        "vtt" => parse_vtt(&content)?,
        "lrc" => anyhow::bail!("Unsupported subtitle format: .lrc ({})", path),
        _ => parse_srt(&content)?,
    };

    Ok((entries, format))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detect_format() {
        assert_eq!(detect_format("movie.srt"), "srt");
        assert_eq!(detect_format("movie.ass"), "ass");
        assert_eq!(detect_format("movie.ssa"), "ass");
        assert_eq!(detect_format("movie.vtt"), "vtt");
        assert_eq!(detect_format("movie.webvtt"), "vtt");
        assert_eq!(detect_format("song.lrc"), "lrc");
        assert_eq!(detect_format("unknown.xyz"), "srt");
    }

    #[test]
    fn test_parse_ass_full() {
        let content = r#"[Script Info]
Title: Sample ASS
ScriptType: v4.00+

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Comment: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,This is a comment to ignore
Dialogue: 0,0:00:01.50,0:00:04.20,Default,Actor1,0,0,0,,{\b1}Hello{\b0}, world!\NHow are you?
Dialogue: 0,0:00:05.00,0:00:08.50,Default,Actor2,0,0,0,,I'm good, thanks, really!
"#;

        let entries = parse_ass(content).unwrap();
        assert_eq!(entries.len(), 2);

        assert_eq!(entries[0].id, 1);
        assert_eq!(entries[0].start_ms, 1500);
        assert_eq!(entries[0].end_ms, 4200);
        assert_eq!(entries[0].text, "Hello, world!\nHow are you?");
        assert_eq!(entries[0].actor.as_deref(), Some("Actor1"));

        assert_eq!(entries[1].id, 2);
        assert_eq!(entries[1].start_ms, 5000);
        assert_eq!(entries[1].end_ms, 8500);
        // Commas in dialogue text must not be truncated
        assert_eq!(entries[1].text, "I'm good, thanks, really!");
        assert_eq!(entries[1].actor.as_deref(), Some("Actor2"));
    }

    #[test]
    fn malformed_ass_timestamps_return_error_with_line_number() {
        let content = "[Events]\nFormat: Start, End, Text\nDialogue: nope,0:00:02.00,Bad start\nDialogue: 0:00:02.00,0:00:60.00,Bad end\nDialogue: 0:00:03.00,0:00:04.00,Good cue\n";
        let error = parse_ass(content).unwrap_err();
        assert!(error.to_string().contains("line 3"));
        assert!(error.to_string().contains("Invalid ASS start timestamp"));
    }

    #[test]
    fn ass_timestamp_rejects_invalid_components_and_overflow() {
        for invalid in [
            "",
            "0:00:01",
            "x:00:01.00",
            "0:60:00.00",
            "0:00:60.00",
            "0:00:01.100",
            "9223372036854775807:00:00.00",
        ] {
            assert!(
                parse_ass_timestamp(invalid).is_err(),
                "accepted {invalid:?}"
            );
        }
        assert_eq!(parse_ass_timestamp("1:02:03.45").unwrap(), 3_723_450);
    }

    #[test]
    fn ass_reversed_timeline_is_reported_with_line_number() {
        let content =
            "[Events]\nFormat: Start, End, Text\nDialogue: 0:00:04.00,0:00:03.00,Reversed\n";
        let error = parse_ass(content).unwrap_err();
        assert!(error.to_string().contains("line 3"));
        assert!(error.to_string().contains("precedes start"));
    }

    #[test]
    fn test_parse_ass_timestamp() {
        assert_eq!(parse_ass_timestamp("0:01:23.45").unwrap(), 83450);
        assert_eq!(parse_ass_timestamp("1:00:00.00").unwrap(), 3600000);
    }

    #[test]
    fn test_strip_ass_tags() {
        assert_eq!(strip_ass_tags(r#"{\b1}Bold text{\b0}"#), "Bold text");
        assert_eq!(
            strip_ass_tags(r#"{\pos(100,200)\fs20}Styled{\r} plain"#),
            "Styled plain"
        );
        assert_eq!(strip_ass_tags("No tags here"), "No tags here");
    }

    #[test]
    fn test_parse_vtt_full() {
        let content = r#"WEBVTT - Sample File

NOTE
This is a comment note that should be ignored

00:01.000 --> 00:04.500 align:start position:20%
<v Roger>Hello <c.yellow>world</c>!

00:05.000 --> 00:09.000
Second line of subtitle
with a line break
"#;

        let entries = parse_vtt(content).unwrap();
        assert_eq!(entries.len(), 2);

        assert_eq!(entries[0].start_ms, 1000);
        assert_eq!(entries[0].end_ms, 4500);
        assert_eq!(entries[0].text, "Hello world!");

        assert_eq!(entries[1].start_ms, 5000);
        assert_eq!(entries[1].end_ms, 9000);
        assert_eq!(
            entries[1].text,
            "Second line of subtitle\nwith a line break"
        );
    }

    #[test]
    fn rejects_malformed_vtt_timestamps() {
        for value in [
            "ab:12.345",
            "00:60.000",
            "60:00.000",
            "-1:00.000",
            "1:02.003",
            "00:00.12",
            "00:00.1234",
            "00:00:00:000",
            "00:00:00.000:01",
            "999999999999999999:00:00.000",
        ] {
            assert!(parse_vtt_timestamp(value).is_err(), "accepted {value}");
        }
        assert_eq!(parse_vtt_timestamp("100:00:00.000").unwrap(), 360_000_000);
    }

    #[test]
    fn test_parse_vtt_timestamp() {
        // MM:SS.mmm
        assert_eq!(parse_vtt_timestamp("01:23.456").unwrap(), 83456);
        // HH:MM:SS.mmm
        assert_eq!(parse_vtt_timestamp("01:02:03.456").unwrap(), 3723456);
    }

    #[test]
    fn test_strip_vtt_tags() {
        assert_eq!(
            strip_vtt_tags("<b>Bold</b> and <i>Italic</i>"),
            "Bold and Italic"
        );
        assert_eq!(strip_vtt_tags("<c.color>Colored</c>"), "Colored");
    }

    #[test]
    fn test_parse_srt() {
        let content =
            "1\n00:00:01,000 --> 00:00:03,000\nFirst\n\n2\n00:00:04,000 --> 00:00:06,000\nSecond\n";
        let entries = parse_srt(content).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].start_ms, 1000);
        assert_eq!(entries[0].text, "First");
        assert_eq!(entries[1].start_ms, 4000);
        assert_eq!(entries[1].text, "Second");
    }

    #[test]
    fn strip_vtt_tags_preserves_unclosed_less_than() {
        assert_eq!(strip_vtt_tags("x < 5"), "x < 5");
        assert_eq!(strip_vtt_tags("x < 5 and <b>bold</b>"), "x < 5 and bold");
        assert_eq!(strip_vtt_tags("x < 5\n<i>italic</i>"), "x < 5\nitalic");
    }

    #[test]
    fn strip_ass_tags_preserves_unclosed_override_braces() {
        assert_eq!(strip_ass_tags(r"x {\unclosed"), r"x {\unclosed");
        assert_eq!(strip_ass_tags(r"{\b1}ok{\b0} {\open"), r"ok {\open");
    }

    #[test]
    fn parse_ass_handles_bom_case_insensitivity_hard_space_and_single_digit_cs() {
        let content = "\u{feff}[Events]\nformat: Start, End, Text\ndialogue: 0:00:01.5,0:00:02.05,Hello\\hworld\n";
        let entries = parse_ass(content).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].start_ms, 1500);
        assert_eq!(entries[0].end_ms, 2050);
        assert_eq!(entries[0].text, "Hello world");

        assert!(parse_ass_timestamp("0.00.01:50").is_err());
        assert!(parse_ass("[Events]\nDialogue: 0:00:01.00,0:00:02.00,No format\n").is_err());
    }

    #[test]
    fn parse_vtt_ignores_style_region_unescapes_entities_and_splits_arrows_flexibly() {
        let content = "WEBVTT\n\nSTYLE\n::cue { color: yellow; }\n\nREGION\nid:top\n\n00:01.000-->00:02.000\n<b>&lt;x &amp; y&gt;&nbsp;ok</b> &amp;lt;literal&amp;gt;\n";
        let entries = parse_vtt(content).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].text, "<x & y> ok &lt;literal&gt;");
    }

    #[test]
    fn parse_srt_splits_timeline_without_spaces_and_preserves_equal_start_order() {
        let content =
            "1\n00:00:01,000-->00:00:02,000\nFirst\n\n2\n00:00:01,000  -->  00:00:02,500\nSecond\n";
        let entries = parse_srt(content).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].text, "First");
        assert_eq!(entries[1].text, "Second");
    }

    #[test]
    fn parse_subtitle_file_rejects_lrc_explicitly() {
        let dir = tempfile::tempdir().unwrap();
        let lrc = dir.path().join("song.lrc");
        std::fs::write(&lrc, "[00:01.00]Lyrics\n").unwrap();
        let err = parse_subtitle_file(lrc.to_str().unwrap()).unwrap_err();
        assert!(err.to_string().contains("Unsupported subtitle format"));
    }
}
