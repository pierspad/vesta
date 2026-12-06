#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

//! Subtitle formatting, statistics, and embedded container track extraction helpers.

use anyhow::Result;
use std::collections::{BTreeMap, HashMap};
use std::str::FromStr;
use vesta_parser::Subtitle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Json,

    Summary,

    Debug,
}

impl FromStr for OutputFormat {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.eq_ignore_ascii_case("json") {
            Ok(Self::Json)
        } else if s.eq_ignore_ascii_case("summary") {
            Ok(Self::Summary)
        } else if s.eq_ignore_ascii_case("debug") {
            Ok(Self::Debug)
        } else {
            anyhow::bail!("Unsupported output format: {s}")
        }
    }
}

impl OutputFormat {
    pub fn parse(s: &str) -> Option<Self> {
        s.parse().ok()
    }
}

pub fn extract(subtitles: &HashMap<u32, Subtitle>, format: OutputFormat) -> Result<String> {
    match format {
        OutputFormat::Json => extract_to_json(subtitles),
        OutputFormat::Summary => Ok(extract_to_summary(subtitles)),
        OutputFormat::Debug => Ok(extract_to_debug(subtitles)),
    }
}

pub fn extract_to_json(subtitles: &HashMap<u32, Subtitle>) -> Result<String> {
    let ordered: BTreeMap<u32, &Subtitle> = subtitles.iter().map(|(&id, sub)| (id, sub)).collect();
    serde_json::to_string_pretty(&ordered)
        .map_err(|e| anyhow::anyhow!("Failed to serialize to JSON: {}", e))
}

pub fn extract_to_summary(subtitles: &HashMap<u32, Subtitle>) -> String {
    let mut lines = vec![format!("Total subtitles: {}\n", subtitles.len())];
    let mut sorted: Vec<_> = subtitles.values().collect();
    sorted.sort_by_key(|s| s.id);

    for sub in sorted {
        lines.push(format!(
            "ID {}: {} --> {} | {}",
            sub.id,
            sub.start.to_srt_string(),
            sub.end.to_srt_string(),
            sub.text.chars().take(50).collect::<String>()
        ));
    }
    lines.join("\n")
}

pub fn extract_to_debug(subtitles: &HashMap<u32, Subtitle>) -> String {
    let mut sorted: Vec<_> = subtitles.values().collect();
    sorted.sort_by_key(|s| s.id);
    format!("{:#?}", sorted)
}

#[derive(Debug, Clone)]
pub struct SubtitleStats {
    pub total_count: usize,

    pub total_duration_seconds: f64,

    pub average_duration_seconds: f64,

    pub shortest_text_length: usize,

    pub longest_text_length: usize,

    pub average_text_length: f64,
}

pub fn calculate_stats(subtitles: &HashMap<u32, Subtitle>) -> SubtitleStats {
    let total_count = subtitles.len();

    if total_count == 0 {
        return SubtitleStats {
            total_count: 0,
            total_duration_seconds: 0.0,
            average_duration_seconds: 0.0,
            shortest_text_length: 0,
            longest_text_length: 0,
            average_text_length: 0.0,
        };
    }

    let mut total_duration_ms: u128 = 0;
    let mut total_text_length = 0;
    let mut shortest_text_length = usize::MAX;
    let mut longest_text_length = 0;

    for subtitle in subtitles.values() {
        let duration = subtitle
            .end
            .total_milliseconds()
            .saturating_sub(subtitle.start.total_milliseconds());
        total_duration_ms += u128::from(duration);

        // Report Unicode scalar values; UTF-8 bytes inflate non-ASCII text.
        let text_len = subtitle.text.chars().count();
        total_text_length += text_len;
        shortest_text_length = shortest_text_length.min(text_len);
        longest_text_length = longest_text_length.max(text_len);
    }

    let total_duration = total_duration_ms as f64 / 1000.0;

    SubtitleStats {
        total_count,
        total_duration_seconds: total_duration,
        average_duration_seconds: total_duration / total_count as f64,
        shortest_text_length,
        longest_text_length,
        average_text_length: total_text_length as f64 / total_count as f64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vesta_parser::{Subtitle, Timestamp};

    fn create_test_subtitle(id: u32, text: &str, start_ms: u32, end_ms: u32) -> Subtitle {
        Subtitle {
            id,
            start: Timestamp::from_milliseconds(start_ms),
            end: Timestamp::from_milliseconds(end_ms),
            text: text.to_string(),
        }
    }

    #[test]
    fn test_extract_to_json() {
        let mut subs = HashMap::new();
        subs.insert(1, create_test_subtitle(1, "Hello", 0, 1000));

        let json = extract_to_json(&subs).unwrap();
        assert!(json.contains("Hello"));
    }

    #[test]
    fn test_extract_to_summary_and_debug() {
        let mut subs = HashMap::new();
        subs.insert(1, create_test_subtitle(1, "First line", 0, 1000));
        subs.insert(2, create_test_subtitle(2, "Second line", 1000, 2500));

        let summary = extract_to_summary(&subs);
        assert!(summary.contains("Total subtitles: 2"));
        assert!(summary.contains("ID 1:"));
        assert!(summary.contains("ID 2:"));

        let debug = extract_to_debug(&subs);
        assert!(debug.contains("First line"));
        assert!(debug.contains("Second line"));

        let res = extract(&subs, OutputFormat::Summary).unwrap();
        assert_eq!(res, summary);
    }

    #[test]
    fn test_output_format_parse() {
        assert_eq!(OutputFormat::parse("json"), Some(OutputFormat::Json));
        assert_eq!(OutputFormat::parse("JSON"), Some(OutputFormat::Json));
        assert_eq!(OutputFormat::parse("summary"), Some(OutputFormat::Summary));
        assert_eq!(OutputFormat::parse("debug"), Some(OutputFormat::Debug));
        assert_eq!(OutputFormat::parse("unknown"), None);
    }

    #[test]
    fn test_calculate_stats_normal() {
        let mut subs = HashMap::new();
        subs.insert(1, create_test_subtitle(1, "Hello", 0, 2000));
        subs.insert(2, create_test_subtitle(2, "World!", 2000, 4000));

        let stats = calculate_stats(&subs);
        assert_eq!(stats.total_count, 2);
        assert_eq!(stats.total_duration_seconds, 4.0);
        assert_eq!(stats.average_duration_seconds, 2.0);
        assert_eq!(stats.shortest_text_length, 5); // "Hello"
        assert_eq!(stats.longest_text_length, 6); // "World!"
        assert_eq!(stats.average_text_length, 5.5);
    }

    #[test]
    fn test_calculate_stats_empty() {
        let subs = HashMap::new();
        let stats = calculate_stats(&subs);
        assert_eq!(stats.total_count, 0);
        assert_eq!(stats.total_duration_seconds, 0.0);
        assert_eq!(stats.shortest_text_length, 0);
        assert_eq!(stats.longest_text_length, 0);
    }

    #[test]
    fn statistics_count_unicode_characters_instead_of_bytes() {
        let mut subs = HashMap::new();
        subs.insert(1, create_test_subtitle(1, "日本語", 0, 1000));
        subs.insert(2, create_test_subtitle(2, "café", 1000, 2000));
        let stats = calculate_stats(&subs);
        assert_eq!(stats.shortest_text_length, 3);
        assert_eq!(stats.longest_text_length, 4);
        assert_eq!(stats.average_text_length, 3.5);
    }

    #[test]
    fn test_calculate_stats_corrupt_inverted_timestamps_no_panic() {
        let mut subs = HashMap::new();
        // End is before start (e.g. corrupt subtitle file)
        subs.insert(1, create_test_subtitle(1, "Broken", 5000, 2000));

        let stats = calculate_stats(&subs);
        assert_eq!(stats.total_count, 1);
        assert_eq!(stats.total_duration_seconds, 0.0); // saturating_sub protects from panic
    }

    #[test]
    fn extract_to_json_is_deterministically_ordered_by_id() {
        let mut subs = HashMap::new();
        subs.insert(10, create_test_subtitle(10, "Ten", 2000, 3000));
        subs.insert(2, create_test_subtitle(2, "Two", 1000, 2000));
        subs.insert(1, create_test_subtitle(1, "One", 0, 1000));

        let json = extract_to_json(&subs).unwrap();
        let pos_1 = json.find("\"1\"").unwrap();
        let pos_2 = json.find("\"2\"").unwrap();
        let pos_10 = json.find("\"10\"").unwrap();
        assert!(pos_1 < pos_2 && pos_2 < pos_10, "{json}");
    }

    #[test]
    fn output_format_from_str_parses_case_insensitively() {
        assert_eq!("json".parse::<OutputFormat>().unwrap(), OutputFormat::Json);
        assert_eq!("JSON".parse::<OutputFormat>().unwrap(), OutputFormat::Json);
        assert_eq!(
            "Summary".parse::<OutputFormat>().unwrap(),
            OutputFormat::Summary
        );
        assert_eq!(
            "dEbUg".parse::<OutputFormat>().unwrap(),
            OutputFormat::Debug
        );
        assert!("xml".parse::<OutputFormat>().is_err());
    }
}

pub mod embedded;
