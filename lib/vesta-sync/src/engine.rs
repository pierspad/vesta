use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::interpolator::{AnchorPoint, TimeMapper};
use crate::sampler::{AdaptiveSampler, SamplerStrategy};
use vesta_parser::{SrtParser, Subtitle, Timestamp};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncState {
    pub srt_path: String,

    pub video_path: Option<String>,

    pub time_mapper: TimeMapper,

    pub checked_indices: Vec<u32>,

    pub sampler_strategy: SamplerStrategy,
}

const HISTORY_LIMIT: usize = 100;

#[derive(Debug, Clone, PartialEq)]
struct AnchorEdit {
    mapper: TimeMapper,
    checked: Vec<u32>,
}

#[derive(Debug)]
pub struct SyncEngine {
    subtitles: HashMap<u32, Subtitle>,

    original_ids: HashSet<u32>,

    sorted_ids: Vec<u32>,

    time_mapper: TimeMapper,

    sampler: AdaptiveSampler,

    srt_path: String,

    video_path: Option<String>,

    current_index: usize,

    // Time order is independent of subtitle IDs and can change after anchors.
    time_index: Vec<(u64, u64, u32)>,
    prefix_max_end: Vec<u64>,
    center_index: Vec<(u64, u32)>,
    undo: Vec<AnchorEdit>,
    redo: Vec<AnchorEdit>,
    grouping: bool,
    index_dirty: bool,
}

impl SyncEngine {
    pub fn new<P: AsRef<Path>>(srt_path: P) -> Result<Self> {
        let path_str = srt_path.as_ref().to_string_lossy().to_string();
        let subtitles = SrtParser::parse_file(&srt_path).context("Failed to load SRT file")?;

        Ok(Self::from_subtitles(
            subtitles,
            SyncState {
                srt_path: path_str,
                video_path: None,
                time_mapper: TimeMapper::new(),
                checked_indices: Vec::new(),
                sampler_strategy: SamplerStrategy::BinarySearch,
            },
        ))
    }

    pub fn from_state(state: SyncState) -> Result<Self> {
        let subtitles = SrtParser::parse_file(&state.srt_path)
            .context("Failed to load SRT file from saved state")?;
        Ok(Self::from_subtitles(subtitles, state))
    }

    fn from_subtitles(mut subtitles: HashMap<u32, Subtitle>, state: SyncState) -> Self {
        let original_ids = subtitles.keys().copied().collect();
        SrtParser::normalize_subtitles(&mut subtitles);
        let mut sorted_ids: Vec<_> = subtitles.keys().copied().collect();
        sorted_ids.sort_unstable();
        let mut sampler = AdaptiveSampler::new(subtitles.len(), state.sampler_strategy);
        for idx in state.checked_indices {
            sampler.mark_checked(idx);
        }
        let mut time_mapper = state.time_mapper;
        time_mapper.normalize();
        let mut engine = Self {
            subtitles,
            original_ids,
            sorted_ids,
            time_mapper,
            sampler,
            srt_path: state.srt_path,
            video_path: state.video_path,
            current_index: 0,
            time_index: Vec::new(),
            prefix_max_end: Vec::new(),
            center_index: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            grouping: false,
            index_dirty: false,
        };
        engine.update_sampler_times();
        engine.rebuild_time_index();
        engine
    }

    fn update_sampler_times(&mut self) {
        let times: Vec<i64> = self
            .sorted_ids
            .iter()
            .filter_map(|id| self.subtitles.get(id))
            .map(|sub| sub.start.milliseconds as i64)
            .collect();

        self.sampler.set_subtitle_times(times);
    }

    pub fn set_video_path<P: AsRef<Path>>(&mut self, path: P) {
        self.video_path = Some(path.as_ref().to_string_lossy().to_string());
    }

    pub fn get_video_path(&self) -> Option<&str> {
        self.video_path.as_deref()
    }

    pub fn srt_path(&self) -> &str {
        &self.srt_path
    }

    pub fn export_state(&self) -> SyncState {
        SyncState {
            srt_path: self.srt_path.clone(),
            video_path: self.video_path.clone(),
            time_mapper: self.time_mapper.clone(),
            checked_indices: self.sampler.get_checked_indices().to_vec(),
            sampler_strategy: self.sampler.strategy(),
        }
    }

    pub fn total_subtitles(&self) -> usize {
        self.subtitles.len()
    }

    pub fn get_subtitle(&self, id: u32) -> Option<&Subtitle> {
        self.subtitles.get(&id)
    }

    pub fn get_synced_subtitle(&self, id: u32) -> Option<Subtitle> {
        self.subtitles.get(&id).map(|sub| {
            let (start, end, _) = self.get_synced_info_for(sub);
            Subtitle {
                id: sub.id,
                start: Timestamp {
                    milliseconds: start,
                },
                end: Timestamp { milliseconds: end },
                text: sub.text.clone(),
            }
        })
    }

    #[inline]
    pub fn get_synced_info_for(&self, sub: &Subtitle) -> (u64, u64, i64) {
        let start_offset = self
            .time_mapper
            .calculate_offset(sub.start.milliseconds as i64);
        let end_offset = self
            .time_mapper
            .calculate_offset(sub.end.milliseconds as i64);
        let start = (sub.start.milliseconds as i64)
            .saturating_add(start_offset)
            .max(0) as u64;
        let end = ((sub.end.milliseconds as i64)
            .saturating_add(end_offset)
            .max(0) as u64)
            .max(start);
        (start, end, start_offset)
    }

    #[inline]
    pub fn get_synced_times(&self, id: u32) -> Option<(u64, u64)> {
        self.subtitles.get(&id).map(|sub| {
            let (start, end, _) = self.get_synced_info_for(sub);
            (start, end)
        })
    }

    pub fn get_all_subtitles(&self) -> Vec<&Subtitle> {
        self.sorted_ids
            .iter()
            .filter_map(|id| self.subtitles.get(id))
            .collect()
    }

    pub fn get_all_synced_subtitles(&self) -> Vec<Subtitle> {
        self.sorted_ids
            .iter()
            .filter_map(|id| self.get_synced_subtitle(*id))
            .collect()
    }

    fn rebuild_time_index(&mut self) {
        let mut intervals: Vec<_> = self
            .sorted_ids
            .iter()
            .filter_map(|&id| {
                self.get_synced_times(id)
                    .map(|(start, end)| (start, end, id))
            })
            .collect();
        intervals.sort_unstable_by_key(|&(start, _, id)| (start, id));
        let mut max_end = 0;
        self.prefix_max_end = intervals
            .iter()
            .map(|&(_, end, _)| {
                max_end = max_end.max(end);
                max_end
            })
            .collect();
        self.center_index = intervals
            .iter()
            .map(|&(start, end, id)| (((start as u128 + end as u128) / 2) as u64, id))
            .collect();
        self.center_index.sort_unstable();
        self.time_index = intervals;
    }

    /// Return the containing subtitle with the latest start (highest ID on ties).
    /// Prefix maxima preserve long overlaps without an arbitrary search window.
    pub fn find_subtitle_at_time(&self, video_time_ms: u64) -> Option<u32> {
        let end = self
            .time_index
            .partition_point(|&(start, _, _)| start <= video_time_ms);
        for i in (0..end).rev() {
            if self.prefix_max_end[i] < video_time_ms {
                break;
            }
            let (_, end, id) = self.time_index[i];
            if end >= video_time_ms {
                return Some(id);
            }
        }
        None
    }

    /// Return the closest subtitle center, breaking equal distances by ID.
    pub fn find_nearest_subtitle(&self, video_time_ms: u64) -> Option<u32> {
        let next = self
            .center_index
            .partition_point(|&(center, _)| center < video_time_ms);
        let before = next
            .checked_sub(1)
            .and_then(|i| self.center_index.get(i))
            .map(|&(center, _)| {
                // Multiple subtitles may share the preceding center; select its first ID.
                self.center_index[self
                    .center_index
                    .partition_point(|&(value, _)| value < center)]
            });
        before
            .into_iter()
            .chain(self.center_index.get(next).copied())
            .min_by_key(|&(center, id)| (center.abs_diff(video_time_ms), id))
            .map(|(_, id)| id)
    }

    pub fn add_anchor(
        &mut self,
        subtitle_id: u32,
        corrected_time_ms: i64,
        is_manual: bool,
    ) -> Result<()> {
        let subtitle = self
            .subtitles
            .get(&subtitle_id)
            .context(format!("Subtitle {} not found", subtitle_id))?;

        let anchor = if is_manual {
            AnchorPoint::new_manual(
                subtitle_id,
                subtitle.start.milliseconds as i64,
                corrected_time_ms,
            )
        } else {
            AnchorPoint::new(
                subtitle_id,
                subtitle.start.milliseconds as i64,
                corrected_time_ms,
            )
        };

        let before = (!self.grouping).then(|| self.anchor_edit());
        self.time_mapper.add_anchor(anchor);
        self.sampler.mark_checked(subtitle_id);
        if self.grouping {
            self.index_dirty = true;
        } else {
            self.rebuild_time_index();
            if let Some(before) = before {
                self.record_anchor_edit(before);
            }
        }

        Ok(())
    }

    pub fn remove_anchor(&mut self, subtitle_id: u32) -> bool {
        if !self.time_mapper.has_anchor(subtitle_id) {
            return false;
        }
        let before = (!self.grouping).then(|| self.anchor_edit());
        let removed = self.time_mapper.remove_anchor(subtitle_id);
        if removed {
            self.sampler.unmark_checked(subtitle_id);
            if self.grouping {
                self.index_dirty = true;
            } else {
                self.rebuild_time_index();
                if let Some(before) = before {
                    self.record_anchor_edit(before);
                }
            }
        }
        removed
    }

    fn anchor_edit(&self) -> AnchorEdit {
        AnchorEdit {
            mapper: self.time_mapper.clone(),
            checked: self.sampler.get_checked_indices().to_vec(),
        }
    }

    fn anchor_state_differs(&self, edit: &AnchorEdit) -> bool {
        edit.mapper != self.time_mapper
            || edit.checked.as_slice() != self.sampler.get_checked_indices()
    }

    fn record_anchor_edit(&mut self, before: AnchorEdit) {
        if !self.grouping && self.anchor_state_differs(&before) {
            if self.undo.len() == HISTORY_LIMIT {
                self.undo.remove(0);
            }
            self.undo.push(before);
            self.redo.clear();
        }
    }

    /// Treat a multi-anchor operation, such as automatic alignment, as one edit.
    pub fn group_anchor_edits<R>(&mut self, operation: impl FnOnce(&mut Self) -> R) -> R {
        let was_grouping = self.grouping;
        let before = (!was_grouping).then(|| self.anchor_edit());
        self.grouping = true;
        let result = operation(self);
        self.grouping = was_grouping;
        if !was_grouping {
            if self.index_dirty {
                self.rebuild_time_index();
                self.index_dirty = false;
            }
            if let Some(before) = before {
                self.record_anchor_edit(before);
            }
        }
        result
    }

    fn restore_anchor_edit(&mut self, edit: AnchorEdit) {
        self.time_mapper = edit.mapper;
        self.sampler.reset();
        for id in edit.checked {
            self.sampler.mark_checked(id);
        }
        self.rebuild_time_index();
        self.index_dirty = false;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        self.redo.push(self.anchor_edit());
        self.restore_anchor_edit(previous);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo.push(self.anchor_edit());
        self.restore_anchor_edit(next);
        true
    }

    pub fn get_current_offset(&self, subtitle_id: u32) -> Option<i64> {
        self.subtitles.get(&subtitle_id).map(|sub| {
            self.time_mapper
                .calculate_offset(sub.start.milliseconds as i64)
        })
    }

    pub fn get_average_offset(&self) -> f64 {
        let anchors = self.time_mapper.get_anchors();
        if anchors.is_empty() {
            return 0.0;
        }

        let sum: i128 = anchors.iter().map(|a| i128::from(a.offset())).sum();
        sum as f64 / anchors.len() as f64
    }

    pub fn suggest_next_index(&self) -> Option<u32> {
        self.sampler.suggest_next(&self.time_mapper)
    }

    pub fn set_sampling_strategy(&mut self, strategy: SamplerStrategy) {
        self.sampler.set_strategy(strategy);
    }

    pub fn anchor_count(&self) -> usize {
        self.time_mapper.anchor_count()
    }

    pub fn get_anchors(&self) -> &[AnchorPoint] {
        self.time_mapper.get_anchors()
    }

    pub fn checked_count(&self) -> usize {
        self.sampler.checked_count()
    }

    pub fn completion_percentage(&self) -> f64 {
        if self.subtitles.is_empty() {
            return 100.0;
        }
        (self.sampler.checked_count() as f64 / self.subtitles.len() as f64) * 100.0
    }

    pub fn save_synced_file<P: AsRef<Path>>(&self, output_path: P) -> Result<()> {
        let synced: HashMap<u32, Subtitle> = self
            .sorted_ids
            .iter()
            .filter(|id| self.original_ids.contains(id))
            .filter_map(|id| self.get_synced_subtitle(*id).map(|s| (*id, s)))
            .collect();

        // The SRT parser accepts u32 hours. Reject unrepresentable mapped times
        // before opening the output rather than publishing a file we cannot read.
        for subtitle in synced.values() {
            for timestamp in [subtitle.start, subtitle.end] {
                anyhow::ensure!(
                    timestamp.milliseconds / 3_600_000 <= u32::MAX as u64,
                    "Subtitle {} exceeds the supported SRT timestamp range",
                    subtitle.id
                );
            }
        }

        SrtParser::save_file(output_path, &synced)
            .context("Failed to save synchronized subtitle file")?;

        Ok(())
    }

    pub fn save_session<P: AsRef<Path>>(&self, session_path: P) -> Result<()> {
        let state = self.export_state();
        let json =
            serde_json::to_string_pretty(&state).context("Failed to serialize session state")?;

        vesta_parser::persistence::atomic_write(session_path, json.as_bytes())
            .context("Failed to save session file")?;

        Ok(())
    }

    pub fn load_session<P: AsRef<Path>>(session_path: P) -> Result<Self> {
        let json = std::fs::read_to_string(&session_path).context("Failed to read session file")?;

        let state: SyncState =
            serde_json::from_str(&json).context("Failed to deserialize session state")?;

        Self::from_state(state)
    }

    pub fn reset(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.time_mapper.clear();
        self.rebuild_time_index();
        self.index_dirty = false;
        self.sampler.reset();
        self.current_index = 0;
    }

    pub fn set_current_index(&mut self, index: usize) {
        if index < self.sorted_ids.len() {
            self.current_index = index;
        }
    }

    pub fn get_current_index(&self) -> usize {
        self.current_index
    }

    pub fn get_current_subtitle_id(&self) -> Option<u32> {
        self.sorted_ids.get(self.current_index).copied()
    }

    pub fn next_subtitle(&mut self) -> Option<u32> {
        if self.current_index + 1 < self.sorted_ids.len() {
            self.current_index += 1;
            self.sorted_ids.get(self.current_index).copied()
        } else {
            None
        }
    }

    pub fn previous_subtitle(&mut self) -> Option<u32> {
        if self.current_index > 0 {
            self.current_index -= 1;
            self.sorted_ids.get(self.current_index).copied()
        } else {
            None
        }
    }

    pub fn go_to_subtitle(&mut self, id: u32) -> bool {
        if let Ok(pos) = self.sorted_ids.binary_search(&id) {
            self.current_index = pos;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extreme_corrected_time_saturates_instead_of_overflowing() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.srt");
        std::fs::write(&source, "1\n00:00:01,000 --> 00:00:02,000\nHello\n").unwrap();
        let mut engine = SyncEngine::new(source).unwrap();
        engine.add_anchor(1, i64::MAX, true).unwrap();
        let synced = engine.get_synced_subtitle(1).unwrap();
        assert_eq!(synced.start.milliseconds, i64::MAX as u64);
        assert_eq!(synced.end.milliseconds, i64::MAX as u64);
        assert_eq!(
            engine.get_synced_times(1),
            Some((i64::MAX as u64, i64::MAX as u64))
        );
        let output = directory.path().join("existing.srt");
        std::fs::write(&output, "existing output").unwrap();
        assert!(engine.save_synced_file(&output).is_err());
        assert_eq!(std::fs::read_to_string(output).unwrap(), "existing output");
    }

    #[test]
    fn session_roundtrip_preserves_sampling_strategy() {
        let directory = tempfile::tempdir().unwrap();
        let srt = directory.path().join("source.srt");
        std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nHello\n").unwrap();
        let mut engine = SyncEngine::new(&srt).unwrap();
        engine.set_sampling_strategy(SamplerStrategy::UniformTime);
        let restored = SyncEngine::from_state(engine.export_state()).unwrap();
        assert_eq!(
            restored.export_state().sampler_strategy,
            SamplerStrategy::UniformTime
        );
    }

    #[test]
    fn time_indexes_match_exhaustive_search_with_overlaps_and_ties() {
        let subtitles = (1..=80_u32)
            .map(|id| {
                let start = u64::from((id * 37) % 40) * 100;
                let end = start + u64::from((id * 19) % 25) * 100;
                (
                    id,
                    Subtitle {
                        id,
                        start: Timestamp {
                            milliseconds: start,
                        },
                        end: Timestamp { milliseconds: end },
                        text: id.to_string(),
                    },
                )
            })
            .collect();
        let mut engine = SyncEngine::from_subtitles(
            subtitles,
            SyncState {
                srt_path: String::new(),
                video_path: None,
                time_mapper: TimeMapper::new(),
                checked_indices: vec![],
                sampler_strategy: SamplerStrategy::BinarySearch,
            },
        );
        for shifted in [false, true] {
            if shifted {
                engine.add_anchor(1, 2_000, true).unwrap();
            }
            for time in (0..8_000).step_by(37) {
                let intervals: Vec<_> = engine
                    .sorted_ids
                    .iter()
                    .map(|&id| {
                        let (start, end) = engine.get_synced_times(id).unwrap();
                        (start, end, id)
                    })
                    .collect();
                let expected = intervals
                    .iter()
                    .filter(|&&(start, end, _)| start <= time && time <= end)
                    .max_by_key(|&&(start, _, id)| (start, id))
                    .map(|&(_, _, id)| id);
                assert_eq!(engine.find_subtitle_at_time(time), expected);
                let nearest = intervals
                    .iter()
                    .min_by_key(|&&(start, end, id)| {
                        let center = ((start as u128 + end as u128) / 2) as u64;
                        (center.abs_diff(time), id)
                    })
                    .map(|&(_, _, id)| id);
                assert_eq!(engine.find_nearest_subtitle(time), nearest);
            }
        }
    }

    #[test]
    fn temporal_search_handles_unsorted_ids_long_overlaps_and_anchor_changes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("unsorted.srt");
        std::fs::write(&path, "1\n00:00:00,000 --> 00:01:40,000\nLong\n\n2\n00:00:50,000 --> 00:00:51,000\nLater\n\n3\n00:00:01,000 --> 00:00:02,000\nEarly\n\n4\n00:00:03,000 --> 00:00:04,000\nFour\n\n5\n00:00:05,000 --> 00:00:06,000\nFive\n\n6\n00:00:07,000 --> 00:00:08,000\nSix\n").unwrap();
        let mut engine = SyncEngine::new(&path).unwrap();
        assert_eq!(engine.find_subtitle_at_time(1_500), Some(3));
        assert_eq!(engine.find_subtitle_at_time(40_000), Some(1));
        assert_eq!(engine.find_nearest_subtitle(49_900), Some(1));
        assert!(engine.go_to_subtitle(6));
        assert_eq!(engine.get_current_subtitle_id(), Some(6));
        assert!(!engine.go_to_subtitle(7));
        engine.add_anchor(1, 10_000, true).unwrap();
        assert_eq!(engine.find_subtitle_at_time(1_500), None);
        assert_eq!(engine.find_subtitle_at_time(11_500), Some(3));
        assert_eq!(engine.find_nearest_subtitle(59_900), Some(1));
        let restored = SyncEngine::from_state(engine.export_state()).unwrap();
        assert_eq!(restored.find_subtitle_at_time(11_500), Some(3));
        assert!(engine.remove_anchor(1));
        assert_eq!(engine.find_subtitle_at_time(1_500), Some(3));
        engine.add_anchor(1, 10_000, true).unwrap();
        engine.reset();
        assert_eq!(engine.find_subtitle_at_time(1_500), Some(3));
    }

    #[test]
    fn test_find_subtitle_at_time() {
        let mut subs = HashMap::new();
        subs.insert(
            1,
            Subtitle {
                id: 1,
                start: Timestamp { milliseconds: 1000 },
                end: Timestamp { milliseconds: 3000 },
                text: "First".to_string(),
            },
        );
        subs.insert(
            2,
            Subtitle {
                id: 2,
                start: Timestamp { milliseconds: 4000 },
                end: Timestamp { milliseconds: 6000 },
                text: "Second".to_string(),
            },
        );
        subs.insert(
            3,
            Subtitle {
                id: 3,
                start: Timestamp { milliseconds: 7000 },
                end: Timestamp { milliseconds: 9000 },
                text: "Third".to_string(),
            },
        );

        let mut engine = SyncEngine {
            subtitles: subs.clone(),
            original_ids: subs.keys().copied().collect(),
            sorted_ids: vec![1, 2, 3],
            time_mapper: TimeMapper::new(),
            sampler: AdaptiveSampler::new(3, SamplerStrategy::BinarySearch),
            srt_path: "test.srt".to_string(),
            video_path: None,
            current_index: 0,
            time_index: Vec::new(),
            prefix_max_end: Vec::new(),
            center_index: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            grouping: false,
            index_dirty: false,
        };

        engine.rebuild_time_index();

        assert_eq!(engine.find_subtitle_at_time(500), None);
        assert_eq!(engine.find_subtitle_at_time(1000), Some(1));
        assert_eq!(engine.find_subtitle_at_time(2000), Some(1));
        assert_eq!(engine.find_subtitle_at_time(3000), Some(1));
        assert_eq!(engine.find_subtitle_at_time(3500), None);
        assert_eq!(engine.find_subtitle_at_time(5000), Some(2));
        assert_eq!(engine.find_subtitle_at_time(8500), Some(3));
        assert_eq!(engine.find_subtitle_at_time(10000), None);

        assert_eq!(engine.find_nearest_subtitle(500), Some(1));
        assert_eq!(engine.find_nearest_subtitle(3400), Some(1));
        assert_eq!(engine.find_nearest_subtitle(3700), Some(2));
        assert_eq!(engine.find_nearest_subtitle(8000), Some(3));
        assert_eq!(engine.find_nearest_subtitle(20000), Some(3));
    }

    #[test]
    fn test_anchor_offset() {
        let mut mapper = TimeMapper::new();
        mapper.add_anchor(AnchorPoint::new(1, 1000, 2000));

        assert_eq!(mapper.calculate_offset(1000), 1000);
    }

    #[test]
    fn normalized_placeholders_are_excluded_from_saved_file() {
        let directory = tempfile::tempdir().unwrap();
        let srt = directory.path().join("source.srt");
        // Gaps: 1 and 3 are present, 2 is missing and will be filled with [...] by normalization
        std::fs::write(
            &srt,
            "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n3\n00:00:05,000 --> 00:00:06,000\nWorld\n",
        )
        .unwrap();

        let engine = SyncEngine::new(&srt).unwrap();
        // The normalized engine internally contains placeholder ID 2
        assert_eq!(engine.subtitles.len(), 3);
        assert!(engine.subtitles.contains_key(&2));
        assert_eq!(engine.subtitles.get(&2).unwrap().text, "[...]");

        let output = directory.path().join("synced.srt");
        engine.save_synced_file(&output).unwrap();

        let saved = SrtParser::parse_file(&output).unwrap();
        assert_eq!(saved.len(), 2);
        assert!(saved.contains_key(&1));
        assert!(!saved.contains_key(&2));
        assert!(saved.contains_key(&3));
    }

    #[test]
    fn session_save_and_load_roundtrip_preserves_video_anchors_checked_and_timings() {
        let directory = tempfile::tempdir().unwrap();
        let srt = directory.path().join("episode.srt");
        let video = directory.path().join("episode.mkv");
        let session = directory.path().join("session.json");
        std::fs::write(
            &srt,
            "1\n00:00:01,000 --> 00:00:02,000\nOne\n\n2\n00:00:13,000 --> 00:00:14,000\nTwo\n\n3\n00:00:25,000 --> 00:00:26,000\nThree\n",
        )
        .unwrap();
        std::fs::write(&video, b"video").unwrap();

        let mut engine = SyncEngine::new(&srt).unwrap();
        engine.set_video_path(&video);
        engine.set_sampling_strategy(SamplerStrategy::UniformTime);
        engine.add_anchor(1, 2_000, true).unwrap();
        engine.add_anchor(3, 27_000, false).unwrap();
        engine.save_session(&session).unwrap();

        let restored = SyncEngine::load_session(&session).unwrap();
        assert_eq!(restored.export_state().srt_path, srt.to_string_lossy());
        assert_eq!(
            restored.get_video_path(),
            Some(video.to_string_lossy().as_ref())
        );
        assert_eq!(restored.anchor_count(), 2);
        assert_eq!(restored.checked_count(), 2);
        assert_eq!(
            restored.export_state().sampler_strategy,
            SamplerStrategy::UniformTime
        );
        assert_eq!(restored.get_synced_times(1), engine.get_synced_times(1));
        assert_eq!(restored.get_synced_times(2), engine.get_synced_times(2));
        assert_eq!(restored.get_synced_times(3), engine.get_synced_times(3));
        assert_eq!(restored.get_synced_times(1).unwrap().0, 2_000);
        assert_eq!(restored.get_synced_times(2).unwrap().0, 14_500);
        assert_eq!(restored.get_synced_times(3).unwrap().0, 27_000);
        assert_eq!(restored.find_subtitle_at_time(14_800), Some(2));
    }

    #[test]
    fn load_session_rejects_missing_corrupt_and_missing_srt_files() {
        let directory = tempfile::tempdir().unwrap();
        assert!(SyncEngine::load_session(directory.path().join("missing.json")).is_err());

        let corrupt = directory.path().join("corrupt.json");
        std::fs::write(&corrupt, "{not valid json").unwrap();
        assert!(SyncEngine::load_session(&corrupt).is_err());

        let missing_srt_session = directory.path().join("missing_srt.json");
        let missing_srt = directory.path().join("gone.srt");
        let state = SyncState {
            srt_path: missing_srt.to_string_lossy().into_owned(),
            video_path: None,
            time_mapper: TimeMapper::new(),
            checked_indices: Vec::new(),
            sampler_strategy: SamplerStrategy::BinarySearch,
        };
        std::fs::write(&missing_srt_session, serde_json::to_string(&state).unwrap()).unwrap();
        assert!(SyncEngine::load_session(&missing_srt_session).is_err());
    }

    #[test]
    fn save_synced_file_applies_multi_anchor_piecewise_retiming() {
        let directory = tempfile::tempdir().unwrap();
        let srt = directory.path().join("source.srt");
        let output = directory.path().join("synced.srt");
        std::fs::write(
            &srt,
            "1\n00:00:10,000 --> 00:00:12,000\nFirst\n\n2\n00:00:20,000 --> 00:00:22,000\nMiddle\n\n3\n00:00:30,000 --> 00:00:32,000\nLast\n",
        )
        .unwrap();

        let mut engine = SyncEngine::new(&srt).unwrap();
        // +1s at 10s -> 11s; +3s at 30s -> 33s; linear interpolation gives +2s at 20s -> 22s.
        engine.add_anchor(1, 11_000, true).unwrap();
        engine.add_anchor(3, 33_000, true).unwrap();
        engine.save_synced_file(&output).unwrap();

        let saved = SrtParser::parse_file(&output).unwrap();
        assert_eq!(saved.len(), 3);
        assert_eq!(saved[&1].start.milliseconds, 11_000);
        assert_eq!(saved[&2].start.milliseconds, 22_000);
        assert_eq!(saved[&3].start.milliseconds, 33_000);
        assert!(saved[&2].end.milliseconds >= saved[&2].start.milliseconds);
    }

    #[test]
    fn reset_clears_anchors_history_checked_and_restores_original_timings() {
        let directory = tempfile::tempdir().unwrap();
        let srt = directory.path().join("source.srt");
        std::fs::write(
            &srt,
            "1\n00:00:01,000 --> 00:00:02,000\nFirst\n\n2\n00:00:04,000 --> 00:00:05,000\nSecond\n",
        )
        .unwrap();

        let mut engine = SyncEngine::new(&srt).unwrap();
        engine.add_anchor(1, 3_000, true).unwrap();
        engine.add_anchor(2, 7_000, true).unwrap();
        assert!(engine.undo());
        assert!(engine.can_undo());
        assert!(engine.can_redo());
        assert!(engine.go_to_subtitle(2));

        engine.reset();
        assert_eq!(engine.total_subtitles(), 2);
        assert_eq!(engine.anchor_count(), 0);
        assert_eq!(engine.checked_count(), 0);
        assert!(!engine.can_undo());
        assert!(!engine.can_redo());
        assert_eq!(engine.get_current_index(), 0);
        assert_eq!(engine.get_synced_times(1), Some((1_000, 2_000)));
        assert_eq!(engine.get_synced_times(2), Some((4_000, 5_000)));
    }

    #[test]
    fn get_average_offset_accumulates_in_i128_without_overflow() {
        let directory = tempfile::tempdir().unwrap();
        let srt = directory.path().join("extreme.srt");
        std::fs::write(
            &srt,
            "1\n00:00:01,000 --> 00:00:02,000\nOne\n\n2\n00:00:03,000 --> 00:00:04,000\nTwo\n",
        )
        .unwrap();
        let mut engine = SyncEngine::new(&srt).unwrap();
        assert_eq!(engine.srt_path(), srt.to_string_lossy());
        engine.add_anchor(1, i64::MAX, true).unwrap();
        engine.add_anchor(2, i64::MAX, true).unwrap();
        let avg = engine.get_average_offset();
        assert!(avg.is_finite());
        assert!(avg > (i64::MAX as f64) * 0.99);
    }

    #[test]
    fn from_state_normalizes_unsorted_and_duplicate_time_mapper_anchors() {
        let directory = tempfile::tempdir().unwrap();
        let srt = directory.path().join("unsorted_state.srt");
        std::fs::write(
            &srt,
            "1\n00:00:10,000 --> 00:00:11,000\nOne\n\n2\n00:00:20,000 --> 00:00:21,000\nTwo\n\n3\n00:00:30,000 --> 00:00:31,000\nThree\n",
        )
        .unwrap();

        let mapper: TimeMapper = serde_json::from_str(
            r#"{"anchors":[
                {"subtitle_index":3,"original_time_ms":30000,"corrected_time_ms":33000,"is_manual":true},
                {"subtitle_index":1,"original_time_ms":10000,"corrected_time_ms":10500,"is_manual":false},
                {"subtitle_index":1,"original_time_ms":10000,"corrected_time_ms":11000,"is_manual":true}
            ]}"#,
        )
        .unwrap();

        let state = SyncState {
            srt_path: srt.to_string_lossy().into_owned(),
            video_path: None,
            time_mapper: mapper,
            checked_indices: vec![3, 1, 1],
            sampler_strategy: SamplerStrategy::BinarySearch,
        };

        let engine = SyncEngine::from_state(state).unwrap();
        let anchors = engine.get_anchors();
        assert_eq!(anchors.len(), 2);
        assert_eq!(anchors[0].subtitle_index, 1);
        assert_eq!(anchors[0].corrected_time_ms, 11_000);
        assert_eq!(anchors[1].subtitle_index, 3);
        assert_eq!(engine.get_synced_times(2).unwrap().0, 22_000);
    }

    #[test]
    fn group_anchor_edits_rebuilds_time_index_at_end_of_group() {
        let directory = tempfile::tempdir().unwrap();
        let srt = directory.path().join("grouped_index.srt");
        std::fs::write(
            &srt,
            "1\n00:00:10,000 --> 00:00:12,000\nOne\n\n2\n00:00:20,000 --> 00:00:22,000\nTwo\n",
        )
        .unwrap();
        let mut engine = SyncEngine::new(&srt).unwrap();
        engine.group_anchor_edits(|e| {
            e.add_anchor(1, 50_000, true).unwrap();
            e.add_anchor(2, 60_000, true).unwrap();
        });
        assert_eq!(engine.find_subtitle_at_time(51_000), Some(1));
        assert_eq!(engine.find_subtitle_at_time(61_000), Some(2));
        assert_eq!(engine.find_subtitle_at_time(11_000), None);
    }
}
