#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

//! Fast and reliable SubRip (`.srt`) subtitle parser, normalizer, and atomic writer.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

pub mod encoding;
pub mod persistence;

/// Represents an SRT timestamp in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timestamp {
    pub milliseconds: u64,
}

impl Timestamp {
    /// Creates a timestamp from hours, minutes, seconds, and milliseconds.
    pub fn new(hours: u32, minutes: u32, seconds: u32, millis: u32) -> Self {
        let total_ms =
            (hours as u64 * 3600 + minutes as u64 * 60 + seconds as u64) * 1000 + millis as u64;
        Self {
            milliseconds: total_ms,
        }
    }

    /// Creates a timestamp directly from milliseconds.
    pub fn from_milliseconds(milliseconds: u32) -> Self {
        Self {
            milliseconds: milliseconds as u64,
        }
    }

    /// Returns the total timestamp duration in milliseconds.
    pub fn total_milliseconds(&self) -> u64 {
        self.milliseconds
    }

    /// Parses an SRT timestamp string (`00:00:20,000` or `00:00:20.000`).
    pub fn from_srt_string(s: &str) -> Result<Self> {
        let trimmed = s.trim();
        let bytes = trimmed.as_bytes();
        // Fast path for standard fixed length format "00:00:00,000" or "00:00:00.000" (12 bytes)
        if bytes.len() == 12
            && bytes[2] == b':'
            && bytes[5] == b':'
            && (bytes[8] == b',' || bytes[8] == b'.')
            && bytes[0].is_ascii_digit()
            && bytes[1].is_ascii_digit()
            && bytes[3].is_ascii_digit()
            && bytes[4].is_ascii_digit()
            && bytes[6].is_ascii_digit()
            && bytes[7].is_ascii_digit()
            && bytes[9].is_ascii_digit()
            && bytes[10].is_ascii_digit()
            && bytes[11].is_ascii_digit()
        {
            let hours = ((bytes[0] - b'0') as u32 * 10) + (bytes[1] - b'0') as u32;
            let minutes = ((bytes[3] - b'0') as u32 * 10) + (bytes[4] - b'0') as u32;
            let seconds = ((bytes[6] - b'0') as u32 * 10) + (bytes[7] - b'0') as u32;
            let millis = ((bytes[9] - b'0') as u32 * 100)
                + ((bytes[10] - b'0') as u32 * 10)
                + (bytes[11] - b'0') as u32;
            anyhow::ensure!(
                minutes < 60 && seconds < 60,
                "Timestamp fields out of range"
            );
            return Ok(Self::new(hours, minutes, seconds, millis));
        }

        let Some((hms, ms_str)) = trimmed.split_once([',', '.']) else {
            anyhow::bail!("Invalid timestamp format: {}", s);
        };

        let mut hms_parts = hms.split(':');
        let hours_str = hms_parts
            .next()
            .ok_or_else(|| anyhow::anyhow!("Invalid timestamp format: {}", s))?;
        let minutes_str = hms_parts
            .next()
            .ok_or_else(|| anyhow::anyhow!("Invalid timestamp format: {}", s))?;
        let seconds_str = hms_parts
            .next()
            .ok_or_else(|| anyhow::anyhow!("Invalid timestamp format: {}", s))?;
        if hms_parts.next().is_some() {
            anyhow::bail!("Invalid timestamp format: {}", s);
        }

        anyhow::ensure!(
            !hours_str.is_empty()
                && hours_str.bytes().all(|b| b.is_ascii_digit())
                && !minutes_str.is_empty()
                && minutes_str.bytes().all(|b| b.is_ascii_digit())
                && !seconds_str.is_empty()
                && seconds_str.bytes().all(|b| b.is_ascii_digit()),
            "Invalid timestamp format: {}",
            s
        );

        let hours: u32 = hours_str.parse().context("Invalid hours")?;
        let minutes: u32 = minutes_str.parse().context("Invalid minutes")?;
        let seconds: u32 = seconds_str.parse().context("Invalid seconds")?;

        anyhow::ensure!(
            (1..=3).contains(&ms_str.len()) && ms_str.bytes().all(|b| b.is_ascii_digit()),
            "Invalid milliseconds in timestamp: {}",
            s
        );
        let raw_ms: u32 = ms_str.parse().context("Invalid milliseconds")?;
        let millis = match ms_str.len() {
            1 => raw_ms * 100,
            2 => raw_ms * 10,
            3 => raw_ms,
            _ => anyhow::bail!("Invalid milliseconds in timestamp: {}", s),
        };

        anyhow::ensure!(
            minutes < 60 && seconds < 60,
            "Timestamp fields out of range"
        );

        Ok(Self::new(hours, minutes, seconds, millis))
    }

    /// Writes the formatted SRT timestamp directly into a string buffer.
    pub fn write_srt_to(&self, out: &mut String) {
        use std::fmt::Write;
        let total_seconds = self.milliseconds / 1000;
        let millis = self.milliseconds % 1000;
        let seconds = total_seconds % 60;
        let total_minutes = total_seconds / 60;
        let minutes = total_minutes % 60;
        let hours = total_minutes / 60;

        let _ = write!(out, "{hours:02}:{minutes:02}:{seconds:02},{millis:03}");
    }

    /// Formats the timestamp as an SRT timestamp string (`HH:MM:SS,mmm`).
    pub fn to_srt_string(&self) -> String {
        let mut s = String::with_capacity(12);
        self.write_srt_to(&mut s);
        s
    }
}

/// Represents a single SRT subtitle cue.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Subtitle {
    pub id: u32,
    pub start: Timestamp,
    pub end: Timestamp,
    pub text: String,
}

impl Subtitle {
    /// Writes the formatted SRT subtitle block directly into a string buffer.
    pub fn write_srt_to(&self, out: &mut String) {
        use std::fmt::Write;
        let _ = writeln!(out, "{}", self.id);
        self.start.write_srt_to(out);
        out.push_str(" --> ");
        self.end.write_srt_to(out);
        let _ = writeln!(out, "\n{}", self.text);
    }

    /// Formats the subtitle cue as an SRT block string.
    pub fn to_srt_string(&self) -> String {
        let mut s = String::with_capacity(32 + self.text.len());
        self.write_srt_to(&mut s);
        s
    }
}

/// Parser and serializer for SubRip (`.srt`) files.
pub struct SrtParser;

impl SrtParser {
    /// Parses an SRT file and returns a `HashMap` mapping 1-based cue IDs to [`Subtitle`] entries.
    ///
    /// Character encoding is detected automatically (BOM, UTF-8/16, legacy code pages);
    /// see [`encoding::read_text_auto`].
    pub fn parse_file<P: AsRef<Path>>(path: P) -> Result<HashMap<u32, Subtitle>> {
        let content = encoding::read_text_auto(path)?;
        Self::parse_string(&content)
    }

    /// Parses an SRT string into a map of cue IDs to [`Subtitle`] entries.
    pub fn parse_string(content: &str) -> Result<HashMap<u32, Subtitle>> {
        let mut subtitles = HashMap::new();
        let mut max_id = 0u32;
        let trimmed = content.trim_start_matches('\u{feff}');
        let mut current_block_lines: Vec<&str> = Vec::with_capacity(4);

        for line in trimmed.lines() {
            let line_trimmed = line.trim();
            if line_trimmed.is_empty() {
                if !current_block_lines.is_empty() {
                    let subtitle = Self::parse_block_lines(&current_block_lines)?;
                    Self::insert_subtitle(&mut subtitles, &mut max_id, subtitle)?;
                    current_block_lines.clear();
                }
            } else {
                current_block_lines.push(line);
            }
        }

        if !current_block_lines.is_empty() {
            let subtitle = Self::parse_block_lines(&current_block_lines)?;
            Self::insert_subtitle(&mut subtitles, &mut max_id, subtitle)?;
        }

        Ok(subtitles)
    }

    fn insert_subtitle(
        subtitles: &mut HashMap<u32, Subtitle>,
        max_id: &mut u32,
        mut subtitle: Subtitle,
    ) -> Result<()> {
        if subtitles.contains_key(&subtitle.id) {
            let next_id = max_id
                .checked_add(1)
                .ok_or_else(|| anyhow::anyhow!("Subtitle ID overflow on duplicate cue ID"))?;
            subtitle.id = next_id;
        }
        *max_id = (*max_id).max(subtitle.id);
        subtitles.insert(subtitle.id, subtitle);
        Ok(())
    }

    /// Parses a single SRT subtitle block.
    pub fn parse_block(block: &str) -> Result<Subtitle> {
        let lines: Vec<&str> = block.lines().collect();
        Self::parse_block_lines(&lines)
    }

    fn parse_block_lines(lines: &[&str]) -> Result<Subtitle> {
        let [id_line, timeline, text_lines @ ..] = lines else {
            anyhow::bail!("Invalid subtitle block");
        };

        // Parse ID
        let id: u32 = id_line.trim().parse().context("Invalid subtitle ID")?;

        // Parse timestamps
        let Some((start_str, end_str)) = timeline.split_once("-->") else {
            anyhow::bail!("Invalid timeline: {}", timeline);
        };

        let start = Timestamp::from_srt_string(start_str.trim())?;
        let end = Timestamp::from_srt_string(end_str.split_whitespace().next().unwrap_or(""))?;

        // Parse text (may span multiple lines or be empty)
        let text = if !text_lines.is_empty() {
            let mut t = String::with_capacity(text_lines.len() * 32);
            for (i, line) in text_lines.iter().enumerate() {
                if i > 0 {
                    t.push('\n');
                }
                t.push_str(line);
            }
            let trimmed = t.trim();
            if trimmed.is_empty() {
                "[...]".to_string()
            } else {
                trimmed.to_string()
            }
        } else {
            "[...]".to_string()
        };

        Ok(Subtitle {
            id,
            start,
            end,
            text,
        })
    }

    /// Maximum number of placeholder IDs generated in a single normalization pass.
    /// Prevents malformed files with huge outlier IDs (e.g. `999999999`) from causing
    /// excessive allocation or iteration.
    const MAX_NORMALIZE_GAP: u32 = 50_000;

    /// Normalizes subtitle numbering by filling missing ID gaps with `"[...]"` placeholders.
    ///
    /// If the gap between the actual cue count and `max_id` exceeds [`Self::MAX_NORMALIZE_GAP`]
    /// or if ID `0` is present (since normalized IDs are 1-based), the map is left unchanged.
    pub fn normalize_subtitles(subtitles: &mut HashMap<u32, Subtitle>) {
        let mut existing_ids: Vec<u32> = subtitles.keys().copied().collect();
        existing_ids.sort_unstable();

        let Some(&max_id) = existing_ids.last() else {
            return;
        };
        // ID zero cannot be represented by the 1-based placeholder sequence.
        // Leave the input untouched instead of underflowing while estimating gaps.
        if existing_ids[0] == 0 {
            return;
        }
        let gap = max_id as u64 - subtitles.len() as u64;
        if gap > Self::MAX_NORMALIZE_GAP as u64 {
            return;
        }

        let mut placeholders = Vec::new();

        // 1. Leading gaps when the first ID > 1
        let first_id = existing_ids[0];
        if first_id > 1 {
            let next_start = subtitles
                .get(&first_id)
                .map(|s| s.start.milliseconds)
                .unwrap_or(1000);
            for id in 1..first_id {
                placeholders.push((id, 0, next_start));
            }
        }

        // 2. Intermediate gaps between consecutive IDs
        for window in existing_ids.windows(2) {
            let curr_id = window[0];
            let next_id = window[1];
            if next_id > curr_id + 1 {
                let prev_end = subtitles
                    .get(&curr_id)
                    .map(|s| s.end.milliseconds)
                    .unwrap_or(0);
                let next_start = subtitles
                    .get(&next_id)
                    .map(|s| s.start.milliseconds)
                    .unwrap_or_else(|| prev_end.saturating_add(1000));
                for id in curr_id + 1..next_id {
                    placeholders.push((id, prev_end, next_start));
                }
            }
        }

        for (id, prev_end, next_start) in placeholders {
            let placeholder_end = next_start.max(prev_end);
            subtitles.insert(
                id,
                Subtitle {
                    id,
                    start: Timestamp {
                        milliseconds: prev_end,
                    },
                    end: Timestamp {
                        milliseconds: placeholder_end,
                    },
                    text: "[...]".to_string(),
                },
            );
        }
    }

    /// Writes the subtitle map to an SRT file atomically, sorted by ascending cue ID.
    pub fn save_file<P: AsRef<Path>>(path: P, subtitles: &HashMap<u32, Subtitle>) -> Result<()> {
        let path = path.as_ref();
        let mut sorted_subs: Vec<_> = subtitles.values().collect();
        sorted_subs.sort_unstable_by_key(|s| s.id);

        let mut content = String::with_capacity(sorted_subs.len() * 64);
        for (i, sub) in sorted_subs.iter().enumerate() {
            sub.write_srt_to(&mut content);
            if i < sorted_subs.len() - 1 {
                content.push('\n');
            }
        }

        persistence::atomic_write(path, content.as_bytes())
            .context("Failed to write subtitle file")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_subtitle_inputs_have_bounded_results() {
        for input in [
            "1",
            "4294967296\n00:00:00,000 --> 00:00:01,000",
            "1\n4294967296:00:00,000 --> 00:00:01,000",
        ] {
            assert!(SrtParser::parse_string(input).is_err(), "{input}");
        }

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.srt");
        std::fs::write(
            &path,
            b"4294967295\n00:00:00,000 --> 00:00:01,000\ncaf\xe9\n",
        )
        .unwrap();
        let mut subtitles = SrtParser::parse_file(&path).unwrap();
        SrtParser::normalize_subtitles(&mut subtitles);
        assert_eq!(subtitles.len(), 1);
        assert_eq!(subtitles[&u32::MAX].text, "café");
    }

    use std::fs;

    #[test]
    fn test_timestamp_parsing() {
        let ts = Timestamp::from_srt_string("00:00:20,000").unwrap();
        assert_eq!(ts.milliseconds, 20000);
        assert_eq!(ts.to_srt_string(), "00:00:20,000");
    }

    #[test]
    fn test_timestamp_dot_parsing() {
        let ts = Timestamp::from_srt_string("00:00:20.500").unwrap();
        assert_eq!(ts.milliseconds, 20500);
        assert_eq!(ts.to_srt_string(), "00:00:20,500");
    }

    #[test]
    fn test_subtitle_parsing() {
        let content = r#"1
00:00:20,000 --> 00:00:24,400
Ciao mondo!

2
00:00:24,600 --> 00:00:27,800
Come stai?"#;

        let subs = SrtParser::parse_string(content).unwrap();
        assert_eq!(subs.len(), 2);
        assert_eq!(subs.get(&1).unwrap().text, "Ciao mondo!");
    }

    #[test]
    fn test_crlf_subtitle_parsing() {
        let content = "1\r\n00:00:20,000 --> 00:00:24,400\r\nCiao mondo!\r\n\r\n2\r\n00:00:24,600 --> 00:00:27,800\r\nCome stai?";
        let subs = SrtParser::parse_string(content).unwrap();
        assert_eq!(subs.len(), 2);
        assert_eq!(subs.get(&1).unwrap().text, "Ciao mondo!");
        assert_eq!(subs.get(&2).unwrap().text, "Come stai?");
    }

    #[test]
    fn test_normalize_subtitles_fills_gaps() {
        let mut subs = HashMap::new();
        subs.insert(
            1,
            Subtitle {
                id: 1,
                start: Timestamp::from_milliseconds(1000),
                end: Timestamp::from_milliseconds(2000),
                text: "First".to_string(),
            },
        );
        subs.insert(
            3,
            Subtitle {
                id: 3,
                start: Timestamp::from_milliseconds(5000),
                end: Timestamp::from_milliseconds(6000),
                text: "Third".to_string(),
            },
        );

        SrtParser::normalize_subtitles(&mut subs);

        assert_eq!(subs.len(), 3);
        assert!(subs.contains_key(&1));
        assert!(subs.contains_key(&2));
        assert!(subs.contains_key(&3));

        let placeholder = subs.get(&2).unwrap();
        assert_eq!(placeholder.text, "[...]");
        assert_eq!(placeholder.start.milliseconds, 2000);
        assert_eq!(placeholder.end.milliseconds, 5000);
    }

    #[test]
    fn test_normalize_subtitles_gap_safety_skips_huge_gap() {
        let mut subs = HashMap::new();
        subs.insert(
            1,
            Subtitle {
                id: 1,
                start: Timestamp::from_milliseconds(1000),
                end: Timestamp::from_milliseconds(2000),
                text: "First".to_string(),
            },
        );
        subs.insert(
            100_000,
            Subtitle {
                id: 100_000,
                start: Timestamp::from_milliseconds(5000),
                end: Timestamp::from_milliseconds(6000),
                text: "Far away".to_string(),
            },
        );

        // Gap is > MAX_NORMALIZE_GAP (50_000). Must NOT allocate 99_998 placeholders.
        SrtParser::normalize_subtitles(&mut subs);
        assert_eq!(subs.len(), 2);
    }

    #[test]
    fn test_invalid_timestamp_returns_err() {
        assert!(Timestamp::from_srt_string("invalid").is_err());
        assert!(Timestamp::from_srt_string("00:00:20").is_err());
        assert!(Timestamp::from_srt_string("00:aa:20,000").is_err());
        assert!(Timestamp::from_srt_string("00:00:20,000:00").is_err());
        assert!(Timestamp::from_srt_string("00:60:00,000").is_err());
        assert!(Timestamp::from_srt_string("00:00:60,000").is_err());
        assert!(Timestamp::from_srt_string("00:00:00,1000").is_err());
    }

    #[test]
    fn normalizing_an_extreme_previous_end_does_not_overflow() {
        let mut subtitles = SrtParser::parse_string(
            "1\n00:00:00,000 --> 00:00:01,000\nOne\n\n3\n00:00:02,000 --> 00:00:03,000\nThree",
        )
        .unwrap();
        subtitles.get_mut(&1).unwrap().end.milliseconds = u64::MAX;
        SrtParser::normalize_subtitles(&mut subtitles);
        assert_eq!(subtitles[&2].start.milliseconds, u64::MAX);
        assert_eq!(subtitles[&2].end.milliseconds, u64::MAX);
    }

    #[test]
    fn normalize_subtitles_with_zero_id_is_safe_and_unchanged() {
        let mut subs = HashMap::new();
        subs.insert(
            0,
            Subtitle {
                id: 0,
                start: Timestamp::from_milliseconds(0),
                end: Timestamp::from_milliseconds(1000),
                text: "Zero".into(),
            },
        );
        // This single entry reproduced the original underflow: max_id - len = 0,
        // then the initial-gap loop tried to iterate 1..0.
        SrtParser::normalize_subtitles(&mut subs);
        assert_eq!(subs.len(), 1);
        assert!(!subs.contains_key(&1));
    }

    #[test]
    fn normalize_subtitles_with_contiguous_zero_based_ids_is_unchanged() {
        let mut subs = HashMap::new();
        for id in 0..3 {
            subs.insert(
                id,
                Subtitle {
                    id,
                    start: Timestamp::from_milliseconds(id * 1000),
                    end: Timestamp::from_milliseconds((id + 1) * 1000),
                    text: format!("{id}"),
                },
            );
        }
        SrtParser::normalize_subtitles(&mut subs);
        assert_eq!(subs.len(), 3);
        assert!(!subs.contains_key(&3));
    }

    #[test]
    fn test_subtitle_to_srt_string_roundtrip() {
        let sub = Subtitle {
            id: 42,
            start: Timestamp::new(1, 23, 45, 678),
            end: Timestamp::new(1, 23, 50, 123),
            text: "Hello\nWorld!".to_string(),
        };

        let srt_str = sub.to_srt_string();
        assert!(srt_str.contains("42"));
        assert!(srt_str.contains("01:23:45,678 --> 01:23:50,123"));
        assert!(srt_str.contains("Hello\nWorld!"));
    }

    #[test]
    fn test_atomic_save_file() {
        let temp_dir = tempfile::tempdir().unwrap();
        let target_path = temp_dir.path().join("test_atomic.srt");

        let mut subs = HashMap::new();
        subs.insert(
            1,
            Subtitle {
                id: 1,
                start: Timestamp::from_milliseconds(1000),
                end: Timestamp::from_milliseconds(2000),
                text: "Hello".to_string(),
            },
        );
        subs.insert(
            2,
            Subtitle {
                id: 2,
                start: Timestamp::from_milliseconds(3000),
                end: Timestamp::from_milliseconds(4000),
                text: "World".to_string(),
            },
        );

        SrtParser::save_file(&target_path, &subs).unwrap();
        assert!(target_path.exists());

        // Ensure no leftover temporary files in directory
        let entries: Vec<_> = fs::read_dir(temp_dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(entries, vec!["test_atomic.srt".to_string()]);

        let parsed = SrtParser::parse_file(&target_path).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed.get(&1).unwrap().text, "Hello");
        assert_eq!(parsed.get(&2).unwrap().text, "World");
    }

    #[test]
    fn parses_srt_end_timestamp_with_trailing_coordinates() {
        let srt =
            "1\n00:00:01,500 --> 00:00:03,250 X1:100 X2:500 Y1:40 Y2:80\nHello positioned world\n";
        let map = SrtParser::parse_string(srt).unwrap();
        let sub = map.get(&1).unwrap();
        assert_eq!(sub.start.total_milliseconds(), 1500);
        assert_eq!(sub.end.total_milliseconds(), 3250);
        assert_eq!(sub.text, "Hello positioned world");
    }

    #[test]
    fn parses_one_and_two_digit_milliseconds_with_correct_scaling() {
        assert_eq!(
            Timestamp::from_srt_string("00:00:20,5")
                .unwrap()
                .milliseconds,
            20_500
        );
        assert_eq!(
            Timestamp::from_srt_string("00:00:20.50")
                .unwrap()
                .milliseconds,
            20_500
        );
        assert_eq!(
            Timestamp::from_srt_string("00:00:20,05")
                .unwrap()
                .milliseconds,
            20_050
        );
    }

    #[test]
    fn rejects_invalid_timestamp_delimiters_and_non_ascii_digits() {
        for bad in [
            "00.00.20:000",
            "00.00.20,000",
            "00:00:20:000",
            "00:00:20,+5",
            "00:00:20,١٢٣",
            "00:00:20,1234",
            "00:00:20,",
        ] {
            assert!(Timestamp::from_srt_string(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn parses_flexible_whitespace_around_timeline_arrow() {
        let srt = "\
1
00:00:01,000-->00:00:02,000
No spaces

2
00:00:02,500\t-->\t00:00:03,500  X1:10
Tabs and coords
";
        let map = SrtParser::parse_string(srt).unwrap();
        assert_eq!(map.len(), 2);
        assert_eq!(map[&1].start.milliseconds, 1000);
        assert_eq!(map[&1].end.milliseconds, 2000);
        assert_eq!(map[&1].text, "No spaces");
        assert_eq!(map[&2].start.milliseconds, 2500);
        assert_eq!(map[&2].end.milliseconds, 3500);
        assert_eq!(map[&2].text, "Tabs and coords");
    }

    #[test]
    fn duplicate_cue_ids_are_preserved_with_next_unused_id() {
        let srt = "\
1
00:00:01,000 --> 00:00:02,000
First

3
00:00:03,000 --> 00:00:04,000
Third

1
00:00:05,000 --> 00:00:06,000
Duplicate one
";
        let map = SrtParser::parse_string(srt).unwrap();
        assert_eq!(map.len(), 3);
        assert_eq!(map[&1].text, "First");
        assert_eq!(map[&3].text, "Third");
        assert_eq!(map[&4].text, "Duplicate one");
        assert_eq!(map[&4].id, 4);
    }

    #[test]
    fn normalize_subtitles_clamps_placeholder_end_so_start_never_exceeds_end() {
        let mut subs = HashMap::new();
        subs.insert(
            1,
            Subtitle {
                id: 1,
                start: Timestamp::from_milliseconds(1000),
                end: Timestamp::from_milliseconds(5000),
                text: "First".to_string(),
            },
        );
        subs.insert(
            3,
            Subtitle {
                id: 3,
                start: Timestamp::from_milliseconds(3000),
                end: Timestamp::from_milliseconds(6000),
                text: "Third".to_string(),
            },
        );

        SrtParser::normalize_subtitles(&mut subs);
        let placeholder = &subs[&2];
        assert_eq!(placeholder.start.milliseconds, 5000);
        assert_eq!(placeholder.end.milliseconds, 5000);
        assert!(placeholder.start.milliseconds <= placeholder.end.milliseconds);
    }
}
