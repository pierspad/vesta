//! Subtitle synchronization engine with piecewise-linear anchor interpolation,
//! adaptive cue sampling, media/subtitle matching, and playback preview transcoding.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

mod engine;
mod interpolator;
pub mod matching;
pub mod playback;
mod sampler;

pub use engine::{SyncEngine, SyncState};
pub use interpolator::{AnchorPoint, TimeMapper};
pub use matching::{
    suggest_companion_subtitle_for_srt, suggest_media_for_srt, suggest_subtitles_for_media,
};
pub use playback::{is_natively_playable, transcode_for_playback};
pub use sampler::{AdaptiveSampler, SamplerStrategy};

#[cfg(test)]
mod history_tests;
