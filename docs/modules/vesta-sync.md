# vesta-sync — anchor-based subtitle re-timing

`lib/vesta-sync` is the deterministic re-timing engine behind Vesta's Sync tab:
you (or an algorithm) place **anchor points** — "subtitle #123 is actually
spoken at 00:41:07.300" — and the engine re-times every subtitle by
piecewise-linear interpolation between anchors. Manual anchors take precedence
over automatic ones.

**Library API highlights**

- `SyncEngine::new(srt_path)` / `from_state` / `load_session` / `save_session` / `srt_path()`
- `add_anchor(subtitle_id, corrected_time_ms, is_manual)` / `remove_anchor` / `group_anchor_edits`
- `undo()` / `redo()` / `can_undo()` / `can_redo()` — bounded 100-step anchor history
- `get_synced_subtitle(id)`, `get_all_synced_subtitles()`, `get_synced_info_for(&sub)`,
  `find_subtitle_at_time(ms)`, `find_nearest_subtitle(ms)`, `get_average_offset()`
- `save_synced_file(output_path)` — writes the re-timed SRT atomically
- `AdaptiveSampler` / `SamplerStrategy` — selects candidate subtitles for checkpoint review
- `matching` module — `suggest_media_for_srt`, `suggest_companion_subtitle_for_srt`, `suggest_subtitles_for_media`, `suggest_target_native_subtitles`
- `playback` module — `is_natively_playable`, `transcode_for_playback` (prepares non-native containers into cached 16 kHz mono PCM WAV via FFmpeg)

The retiming engine is synchronous pure logic over `vesta-parser` types, with
serializable state (`SyncState`) for session persistence. The separate `playback`
module invokes FFmpeg to prepare non-native containers and cache audio for the
desktop player; it is not part of anchor interpolation.

## Use as a binary

The standalone CLI applies explicit manual anchors without the GUI:

```sh
cargo run -p vesta-sync-cli -- --input movie.srt --output movie.synced.srt \
  --anchor 1:2500 --anchor 123:2467300
cargo run -p vesta-sync-cli -- --input movie.srt --output movie.synced.srt \
  --anchor 1:2500 --json
```

Each anchor specifies a subtitle ID and its corrected start in milliseconds.
The CLI validates IDs and time order before writing. One anchor shifts the whole
file; multiple anchors interpolate drift. Pass `--json` to keep `stderr` quiet
and emit JSON-Lines `progress` (`0.0` and `100.0`) and `result` events
(`subtitle_count`, `anchor_count`, `average_offset_ms`, `anchors`) on `stdout`.
See the [CLI guide](../../cli/vesta-sync-cli/README.md) and
[`docs/CLI.md`](../CLI.md) for validation and output semantics.
For automatic anchor discovery from media use the
[`vesta-autosync`](vesta-autosync.md) CLI, which drives this engine end-to-end
(`SRT + media → anchors → synced SRT`).

## Use as a Rust dependency

```toml
[dependencies]
vesta-sync = { git = "https://github.com/vesta-learning/vesta" }
anyhow = "1"
```

```rust
use vesta_sync::SyncEngine;

fn main() -> anyhow::Result<()> {
    let mut engine = SyncEngine::new("movie.srt")?;
    let mut subtitles = engine.get_all_synced_subtitles();
    subtitles.sort_by_key(|subtitle| subtitle.start.milliseconds);
    let first = subtitles.first().ok_or_else(|| anyhow::anyhow!("The input subtitle file is empty"))?;
    // corrected_time_ms is an absolute media timestamp, not a delta.
    engine.add_anchor(first.id, first.start.milliseconds as i64 + 2_500, true)?;
    if let Some(last) = subtitles.last().filter(|last| last.id != first.id) {
        // Use the final subtitle's actual ID; IDs may have gaps.
        let corrected_last = (last.start.milliseconds as i64 + 4_000)
            .max(first.start.milliseconds as i64 + 2_501);
        engine.add_anchor(last.id, corrected_last, true)?;
    }
    engine.save_synced_file("movie.synced.srt")?;
    Ok(())
}
```

## Extract it standalone

Copying directories alone is insufficient because manifests inherit workspace
dependencies, edition and Rust version. Keep the root workspace and select the
package with `cargo build -p vesta-sync-cli`, or rewrite the inherited fields and
the parser dependency for your own workspace. The parser also needs
`chardetng` and `encoding_rs` for charset detection.
