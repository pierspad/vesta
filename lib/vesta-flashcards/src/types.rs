use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubEntry {
    pub id: u32,
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,

    pub actor: Option<String>,

    pub style: Option<String>,

    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchedLine {
    pub index: usize,
    pub subs1: SubEntry,
    pub subs2: Option<SubEntry>,
    pub active: bool,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excluded_by: Option<Exclusion>,
    pub leading_context: Vec<usize>,

    pub trailing_context: Vec<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SubFileInfo {
    pub path: String,
    pub format: String,
    pub count: usize,
    pub first_text: String,
    pub last_text: String,

    pub actors: Vec<String>,
    pub duration_ms: i64,
}

/// Container/codec for the per-card snapshot.
///
/// Each variant owns its file extension and its ffmpeg arguments so adding a
/// format never means hunting through the exporters for a hardcoded `"jpg"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnapshotFormat {
    Jpeg,
    #[default]
    Webp,
    Avif,
}

impl SnapshotFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
            Self::Avif => "avif",
        }
    }

    /// Encoder arguments for a single still frame.
    ///
    /// `quality` is always the same user-facing 0-100 scale (100 = best), which
    /// each format maps onto its own native scale — two of which are inverted.
    pub fn ffmpeg_args(self, quality: u8) -> Vec<String> {
        let q = quality.min(100) as u32;
        match self {
            // ffmpeg's -q:v for mjpeg runs 2 (best) to 31 (worst).
            Self::Jpeg => {
                let qv = 31 - (q * 29 + 50) / 100;
                vec![
                    "-pix_fmt".into(),
                    "yuvj420p".into(),
                    "-q:v".into(),
                    qv.to_string(),
                ]
            }
            // libwebp's -quality is already 0-100, best at 100.
            Self::Webp => vec![
                "-c:v".into(),
                "libwebp".into(),
                "-quality".into(),
                q.to_string(),
            ],
            // libaom's -crf runs 0 (best) to 63 (worst), but the bottom of
            // that range is visually lossless and produces files *larger*
            // than WebP -- which defeats the reason to pick AVIF. Map onto
            // the window that is actually useful for stills.
            Self::Avif => {
                const AVIF_BEST_CRF: u32 = 20;
                let crf = 63 - (q * (63 - AVIF_BEST_CRF) + 50) / 100;
                vec![
                    "-c:v".into(),
                    "libaom-av1".into(),
                    "-still-picture".into(),
                    "1".into(),
                    "-crf".into(),
                    crf.to_string(),
                ]
            }
        }
    }
}

/// Container/codec for the per-card audio clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioFormat {
    /// Plays everywhere including AnkiMobile; stays the default for that reason.
    #[default]
    Mp3,
    /// ~2.3x smaller at 64k, but AnkiMobile (iOS) cannot decode Opus in Ogg.
    Opus,
}

impl AudioFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp3 => "mp3",
            Self::Opus => "opus",
        }
    }

    pub fn ffmpeg_args(self, bitrate: u32) -> Vec<String> {
        match self {
            Self::Mp3 => vec![
                "-ab".into(),
                format!("{bitrate}k"),
                "-ar".into(),
                "44100".into(),
                "-f".into(),
                "mp3".into(),
            ],
            Self::Opus => vec![
                "-c:a".into(),
                "libopus".into(),
                "-b:a".into(),
                format!("{bitrate}k"),
            ],
        }
    }
}

fn default_snapshot_quality() -> u8 {
    80
}

#[derive(Debug, Clone, Deserialize)]
pub struct FlashcardConfig {
    pub target_subs_path: String,
    pub native_subs_path: Option<String>,
    pub video_path: Option<String>,
    pub audio_path: Option<String>,
    pub output_dir: String,

    /// Compatibility field. Generation always uses target subtitle timings.
    /// Accepted for existing configs; changing it does not select native timings.
    pub use_timings_from: String,
    pub span_start_ms: Option<i64>,
    pub span_end_ms: Option<i64>,
    pub time_shift_target_ms: i64,
    pub time_shift_native_ms: i64,

    pub filters: SubtitleFilters,

    pub context: ContextConfig,

    pub combine_sentences: bool,
    pub continuation_chars: String,

    pub generate_audio: bool,
    pub audio_bitrate: u32,
    pub audio_track_index: Option<usize>,
    pub normalize_audio: bool,
    #[serde(default)]
    pub audio_boost: bool,
    #[serde(default)]
    pub audio_gain_db: i32,
    pub audio_pad_start_ms: i64,
    pub audio_pad_end_ms: i64,

    #[serde(default)]
    pub audio_format: AudioFormat,

    pub generate_snapshots: bool,
    pub snapshot_width: u32,
    pub snapshot_height: u32,
    pub crop_bottom: u32,

    #[serde(default)]
    pub snapshot_format: SnapshotFormat,
    #[serde(default = "default_snapshot_quality")]
    pub snapshot_quality: u8,

    pub generate_video_clips: bool,
    pub video_codec: String,
    pub h264_preset: String,

    #[serde(default = "default_video_hw_accel")]
    pub video_hw_accel: String,
    pub video_bitrate: u32,
    pub video_audio_bitrate: u32,
    pub video_pad_start_ms: i64,
    pub video_pad_end_ms: i64,
    #[serde(default)]
    pub video_width: Option<u32>,
    #[serde(default)]
    pub video_height: Option<u32>,
    #[serde(default = "default_true")]
    pub optimize_video: bool,

    pub deck_name: String,
    pub episode_number: u32,

    pub export_format: Option<String>,

    pub note_type_name: Option<String>,

    pub field_names: Option<FieldNamesConfig>,

    pub output_fields: OutputFields,

    pub cpu_cores: Option<usize>,

    pub card_front_html: Option<String>,
    pub card_back_html: Option<String>,
    pub card_css: Option<String>,

    #[serde(default)]
    pub target_language: Option<String>,
    /// Add optional external word lookup to APKG card templates. No network at export.
    #[serde(default = "default_true")]
    pub dictionary_lookup: bool,
    #[serde(default = "default_true")]
    pub auto_card_font: bool,
    #[serde(default = "default_true")]
    pub embed_card_font: bool,
}

fn default_video_hw_accel() -> String {
    "auto".to_string()
}

impl Default for FlashcardConfig {
    fn default() -> Self {
        Self {
            target_subs_path: String::new(),
            native_subs_path: None,
            video_path: None,
            audio_path: None,
            output_dir: String::new(),
            use_timings_from: "target".to_string(),
            span_start_ms: None,
            span_end_ms: None,
            time_shift_target_ms: 0,
            time_shift_native_ms: 0,
            filters: SubtitleFilters::default(),
            context: ContextConfig::default(),
            combine_sentences: false,
            continuation_chars: String::new(),
            generate_audio: false,
            audio_bitrate: 128,
            audio_track_index: None,
            normalize_audio: true,
            audio_boost: false,
            audio_gain_db: 0,
            audio_pad_start_ms: 0,
            audio_pad_end_ms: 0,
            audio_format: AudioFormat::default(),
            generate_snapshots: false,
            snapshot_width: 256,
            snapshot_height: 144,
            crop_bottom: 0,
            snapshot_format: SnapshotFormat::default(),
            snapshot_quality: default_snapshot_quality(),
            generate_video_clips: false,
            video_codec: "h264".to_string(),
            h264_preset: "ultrafast".to_string(),
            video_hw_accel: default_video_hw_accel(),
            video_bitrate: 1000,
            video_audio_bitrate: 128,
            video_pad_start_ms: 0,
            video_pad_end_ms: 0,
            video_width: None,
            video_height: None,
            optimize_video: true,
            deck_name: String::new(),
            episode_number: 1,
            export_format: Some("tsv".to_string()),
            note_type_name: None,
            field_names: None,
            output_fields: OutputFields::default(),
            cpu_cores: None,
            card_front_html: None,
            card_back_html: None,
            card_css: None,
            target_language: None,
            dictionary_lookup: true,
            auto_card_font: true,
            embed_card_font: true,
        }
    }
}

impl FlashcardConfig {
    pub fn benchmark(
        target_subs_path: String,
        native_subs_path: String,
        video_path: String,
        output_dir: String,
        export_format: String,
        has_audio: bool,
        cpu_cores: Option<usize>,
    ) -> Self {
        Self {
            target_subs_path,
            native_subs_path: Some(native_subs_path),
            audio_path: has_audio.then(|| video_path.clone()),
            video_path: Some(video_path),
            output_dir,
            generate_audio: has_audio,
            generate_snapshots: true,
            generate_video_clips: true,
            deck_name: "BenchmarkDeck".to_string(),
            export_format: Some(export_format),
            output_fields: OutputFields {
                include_audio: true,
                include_snapshot: true,
                include_video: true,
                ..OutputFields::default()
            },
            cpu_cores,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SubtitleFilters {
    pub include_words: Option<String>,
    pub exclude_words: Option<String>,
    pub exclude_duplicates_subs1: bool,
    #[serde(default)]
    pub excluded_sentence_hashes: std::sync::Arc<std::collections::HashSet<String>>,
    pub exclude_duplicates_subs2: bool,
    pub min_chars: Option<usize>,
    pub max_chars: Option<usize>,
    pub min_duration_ms: Option<i64>,
    pub max_duration_ms: Option<i64>,
    pub exclude_styled: bool,
    pub actor_filter: Option<String>,
    pub only_cjk: bool,
    pub remove_no_match: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ContextConfig {
    pub leading: usize,
    pub trailing: usize,
    pub max_gap_seconds: f64,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
pub struct OutputFields {
    pub include_tag: bool,
    pub include_sequence: bool,
    pub include_audio: bool,
    pub include_snapshot: bool,
    pub include_video: bool,
    pub include_subs1: bool,
    pub include_subs2: bool,

    #[serde(default = "default_true")]
    pub include_reading: bool,
    #[serde(default = "default_true")]
    pub include_notes: bool,
}

impl Default for OutputFields {
    fn default() -> Self {
        Self {
            include_tag: true,
            include_sequence: true,
            include_audio: false,
            include_snapshot: false,
            include_video: false,
            include_subs1: true,
            include_subs2: true,
            include_reading: true,
            include_notes: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldNamesConfig {
    pub expression: String,
    pub meaning: String,
    pub reading: String,
    pub audio: String,
    pub snapshot: String,
    pub video: String,
    pub tags: String,
    pub sequence_marker: String,
    pub notes: String,
}

impl Default for FieldNamesConfig {
    fn default() -> Self {
        Self {
            expression: "Expression".to_string(),
            meaning: "Meaning".to_string(),
            reading: "Reading".to_string(),
            audio: "Audio".to_string(),
            snapshot: "Snapshot".to_string(),
            video: "Video".to_string(),
            tags: "Tags".to_string(),
            sequence_marker: "SequenceMarker".to_string(),
            notes: "Notes".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AudioTrackInfo {
    pub index: usize,
    pub stream_index: usize,
    pub codec: Option<String>,
    pub language: Option<String>,
    pub title: Option<String>,
    pub channels: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FlashcardProgressEvent {
    pub stage: String,
    pub message: String,
    pub current: usize,
    pub total: usize,
    pub percentage: f64,
    pub params: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FlashcardResult {
    pub success: bool,
    pub message: String,
    pub cards_generated: usize,
    pub audio_clips: usize,
    pub snapshots: usize,
    pub video_clips: usize,
    pub tsv_path: Option<String>,
    pub apkg_path: Option<String>,

    /// Size of what was actually written: the apkg file, or the sum of the
    /// media directory for TSV output. Exact, unlike a pre-generation estimate.
    pub output_size_bytes: u64,
}

#[cfg(test)]
mod format_tests {
    use super::*;

    fn arg_after(args: &[String], flag: &str) -> String {
        let i = args.iter().position(|a| a == flag).expect("flag present");
        args[i + 1].clone()
    }

    #[test]
    fn webp_quality_passes_through_unchanged() {
        for q in [0u8, 1, 50, 99, 100] {
            let args = SnapshotFormat::Webp.ffmpeg_args(q);
            assert_eq!(arg_after(&args, "-quality"), q.to_string());
        }
    }

    #[test]
    fn jpeg_quality_scale_is_inverted_and_within_ffmpeg_range() {
        // Best user quality must map to ffmpeg's *lowest* -q:v, not its highest.
        assert_eq!(
            arg_after(&SnapshotFormat::Jpeg.ffmpeg_args(100), "-q:v"),
            "2"
        );
        assert_eq!(
            arg_after(&SnapshotFormat::Jpeg.ffmpeg_args(0), "-q:v"),
            "31"
        );

        let mut previous = 32u32;
        for q in 0..=100u8 {
            let qv: u32 = arg_after(&SnapshotFormat::Jpeg.ffmpeg_args(q), "-q:v")
                .parse()
                .unwrap();
            assert!(
                (2..=31).contains(&qv),
                "q={q} produced out-of-range -q:v {qv}"
            );
            assert!(qv <= previous, "q={q} did not decrease -q:v monotonically");
            previous = qv;
        }
    }

    #[test]
    fn avif_crf_scale_is_inverted_and_within_libaom_range() {
        assert_eq!(
            arg_after(&SnapshotFormat::Avif.ffmpeg_args(100), "-crf"),
            "20"
        );
        assert_eq!(
            arg_after(&SnapshotFormat::Avif.ffmpeg_args(0), "-crf"),
            "63"
        );

        let mut previous = 64u32;
        for q in 0..=100u8 {
            let crf: u32 = arg_after(&SnapshotFormat::Avif.ffmpeg_args(q), "-crf")
                .parse()
                .unwrap();
            assert!(crf <= 63, "q={q} produced out-of-range -crf {crf}");
            assert!(crf <= previous, "q={q} did not decrease -crf monotonically");
            previous = crf;
        }
    }

    #[test]
    fn quality_above_100_is_clamped_not_wrapped() {
        assert_eq!(
            arg_after(&SnapshotFormat::Jpeg.ffmpeg_args(255), "-q:v"),
            arg_after(&SnapshotFormat::Jpeg.ffmpeg_args(100), "-q:v")
        );
        assert_eq!(
            arg_after(&SnapshotFormat::Webp.ffmpeg_args(255), "-quality"),
            "100"
        );
    }

    #[test]
    fn extensions_match_the_encoder_that_writes_them() {
        assert_eq!(SnapshotFormat::Jpeg.extension(), "jpg");
        assert_eq!(SnapshotFormat::Webp.extension(), "webp");
        assert_eq!(SnapshotFormat::Avif.extension(), "avif");
        assert_eq!(AudioFormat::Mp3.extension(), "mp3");
        assert_eq!(AudioFormat::Opus.extension(), "opus");
    }

    #[test]
    fn audio_bitrate_reaches_the_right_flag_per_codec() {
        assert_eq!(arg_after(&AudioFormat::Mp3.ffmpeg_args(128), "-ab"), "128k");
        let opus = AudioFormat::Opus.ffmpeg_args(64);
        assert_eq!(arg_after(&opus, "-b:a"), "64k");
        assert_eq!(arg_after(&opus, "-c:a"), "libopus");
    }

    #[test]
    fn defaults_are_webp_and_mp3() {
        let c = FlashcardConfig::default();
        assert_eq!(c.snapshot_format, SnapshotFormat::Webp);
        assert_eq!(c.audio_format, AudioFormat::Mp3);
        assert_eq!(c.snapshot_quality, 80);
    }

    #[test]
    fn configs_written_before_these_fields_existed_still_deserialize() {
        let legacy = r#"{
            "target_subs_path": "a.srt", "native_subs_path": null, "video_path": null,
            "audio_path": null, "output_dir": "/tmp", "use_timings_from": "target",
            "span_start_ms": null, "span_end_ms": null, "time_shift_target_ms": 0,
            "time_shift_native_ms": 0,
            "filters": {
                "include_words": null, "exclude_words": null,
                "exclude_duplicates_subs1": false, "exclude_duplicates_subs2": false,
                "min_chars": null, "max_chars": null,
                "min_duration_ms": null, "max_duration_ms": null,
                "exclude_styled": false, "actor_filter": null,
                "only_cjk": false, "remove_no_match": false
            },
            "context": { "leading": 0, "trailing": 0, "max_gap_seconds": 0.0 },
            "combine_sentences": false, "continuation_chars": "",
            "generate_audio": true, "audio_bitrate": 128, "audio_track_index": null,
            "normalize_audio": false, "audio_pad_start_ms": 0, "audio_pad_end_ms": 0,
            "generate_snapshots": true, "snapshot_width": 240, "snapshot_height": 160,
            "crop_bottom": 0, "generate_video_clips": false, "video_codec": "h264",
            "h264_preset": "medium", "video_bitrate": 800, "video_audio_bitrate": 128,
            "video_pad_start_ms": 0, "video_pad_end_ms": 0, "deck_name": "D",
            "episode_number": 1, "export_format": "tsv", "note_type_name": null,
            "field_names": null, "output_fields": {
                "include_tag": true, "include_sequence": true, "include_audio": true,
                "include_snapshot": true, "include_video": false,
                "include_subs1": true, "include_subs2": true
            },
            "cpu_cores": null, "card_front_html": null, "card_back_html": null,
            "card_css": null
        }"#;
        let c: FlashcardConfig = serde_json::from_str(legacy).expect("legacy config parses");
        assert_eq!(c.snapshot_format, SnapshotFormat::Webp);
        assert_eq!(c.snapshot_quality, 80);
        assert_eq!(c.audio_format, AudioFormat::Mp3);
        assert_eq!(c.video_width, None);
        assert_eq!(c.video_height, None);
    }

    #[test]
    fn video_dimensions_deserialize_when_present() {
        let json = r#"{
            "target_subs_path": "a.srt", "native_subs_path": null, "video_path": null,
            "audio_path": null, "output_dir": "/tmp", "use_timings_from": "target",
            "span_start_ms": null, "span_end_ms": null, "time_shift_target_ms": 0,
            "time_shift_native_ms": 0,
            "filters": {
                "include_words": null, "exclude_words": null,
                "exclude_duplicates_subs1": false, "exclude_duplicates_subs2": false,
                "min_chars": null, "max_chars": null,
                "min_duration_ms": null, "max_duration_ms": null,
                "exclude_styled": false, "actor_filter": null,
                "only_cjk": false, "remove_no_match": false
            },
            "context": { "leading": 0, "trailing": 0, "max_gap_seconds": 0.0 },
            "combine_sentences": false, "continuation_chars": "",
            "generate_audio": true, "audio_bitrate": 128, "audio_track_index": null,
            "normalize_audio": false, "audio_pad_start_ms": 0, "audio_pad_end_ms": 0,
            "generate_snapshots": true, "snapshot_width": 640, "snapshot_height": 360,
            "crop_bottom": 0, "generate_video_clips": true, "video_codec": "h264",
            "h264_preset": "medium", "video_bitrate": 800, "video_audio_bitrate": 128,
            "video_pad_start_ms": 0, "video_pad_end_ms": 0,
            "video_width": 426, "video_height": 240,
            "deck_name": "D", "episode_number": 1, "export_format": "tsv",
            "note_type_name": null, "field_names": null, "output_fields": {
                "include_tag": true, "include_sequence": true, "include_audio": true,
                "include_snapshot": true, "include_video": true,
                "include_subs1": true, "include_subs2": true
            },
            "cpu_cores": null, "card_front_html": null, "card_back_html": null,
            "card_css": null
        }"#;
        let c: FlashcardConfig = serde_json::from_str(json).expect("config parses");
        assert_eq!(c.snapshot_width, 640);
        assert_eq!(c.snapshot_height, 360);
        assert_eq!(c.video_width, Some(426));
        assert_eq!(c.video_height, Some(240));
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewLine {
    pub index: usize,
    pub subs1_text: String,
    pub subs2_text: Option<String>,
    pub start_ms: i64,
    pub end_ms: i64,
    pub duration_ms: i64,
    pub active: bool,
    pub actor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excluded_by: Option<Exclusion>,
    pub leading_context: Vec<usize>,
    pub trailing_context: Vec<usize>,
}

/// First rule to exclude a preview candidate, in pipeline order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Exclusion {
    Span,
    IncludeWords,
    ExcludeWords,
    DuplicateTranslation,
    MinChars,
    MaxChars,
    MinDuration,
    MaxDuration,
    Styled,
    Actor,
    Cjk,
    Unmatched,
    Anki,
    Duplicate,
    Plugin(String),
}
