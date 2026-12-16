# Quality and Release Verification

This manual defines the automated verification gates, regression test scopes, performance benchmarks, and installed-product smoke checks for Vesta. See [`ARCHITECTURE.md`](ARCHITECTURE.md) for system boundaries and [`library-integration.md`](library-integration.md) for downstream crate requirements.

---

## 1. Automated Verification Gates

Run the complete local verification gate from the repository root with Python 3.11 or newer (after `npm ci` in `apps/vesta-gui`). The scorecard parser used by the gates and Git hooks requires the standard-library `tomllib` module:

```bash
python3 build-scripts/quality_check.py --desktop --smoke
```

| Command | Scope |
|---|---|
| `python3 build-scripts/quality_check.py` | Headless gate: runs `test_quality_check.py`, `test_release_workflows.py`, `test_ci_apt.py`, `check_tauri_versions.py`, `test_tauri_versions.py`, `check_doc_contracts.py`, `test_doc_contracts.py`, `browser_ipc_contract.py --check`, `test_browser_ipc_contract.py`, `check_library_integration.py`, `generate_scorecard.py --check`, `scorecard_db.py check`, `test_scorecard.py`, and `test_git_hooks.py`; in `apps/vesta-gui`, runs `npm run check`, `npm run check:ui`, `npm test`, `npm run test:dev-css`, `npm run check:i18n`, `check_missing_translations.py --fail-on-issues`, and `npm run build`; then runs `cargo fmt --all --check`, strict `cargo clippy` (`-D warnings`), headless `cargo test --locked --workspace --exclude whisper-bench --exclude vesta`, and `check_internal_crate_versions.sh` (plus `scorecard_db.py impact --since origin/dev` when `origin/dev` is present, and optional `--prune-target` / `--prune-only`). |
| `python3 build-scripts/quality_check.py --desktop` | Adds desktop native Rust tests (`vesta` Tauri package, including 109 registered IPC commands). |
| `python3 build-scripts/quality_check.py --desktop --smoke` | Builds `vesta-flashcards-cli` + `vesta-cli` and adds the synthetic 20-second FFmpeg/APKG media generation smoke test (`quality_smoke.py`). |
| `python3 build-scripts/check_doc_contracts.py` | Verifies documentation links/anchors, per-subcommand CLI flags, 24 MCP tools, 110 Tauri IPC commands, AST-extracted Plugin SDK builder parity, and full Rust public API signature/field hashes against [`docs/contracts_manifest.json`](contracts_manifest.json). Enforced locally in `quality_check.py` and in CI (`ci.yml`, `release.yml`). |
| `cargo fmt --all --check` | Rust formatting check across the workspace. |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | Strict lint gate across all workspace targets. |
| `cargo test --locked --workspace` | Full workspace Rust test suite (including `vesta` and `whisper-bench`). |

During daily iteration on Linux `x86_64`, [`.cargo/config.toml`](../.cargo/config.toml) routes linking through `clang` + `mold` (install `clang` and `mold` locally) and you can keep compile/link loops fast with targeted crate tests (for example `cargo test --locked -p vesta-parser -p vesta-apkg`), reserving full `--desktop` / `vulkan` builds for final verification gates and CI.

Stable publication (`vX.Y.Z`) runs automatically on `main` pushes and development prereleases (`vX.Y.Z-dev.N`) run automatically on `dev` pushes. Both branches wait for the successful `ci.yml` push workflow on the exact release commit, including workspace tests and strict Clippy; a missing, failed, or skipped run blocks `semantic-release`. Generated scorecard metrics and the SQLite database are checked before expensive release validation. `python3 build-scripts/test_release_workflows.py` validates release triggers, queueing, platform prerequisites, and tag/version agreement.

---

### Linux development file watchers

When Linux's inotify watch quota is already exhausted at startup, Vite automatically
uses polling at 300 ms intervals and prints one diagnostic. This applies to both
`sh run_gui.sh` and `npm run dev`; polling can use more CPU than native file events.
Set `CHOKIDAR_USEPOLLING=true` to force polling if the quota runs out during startup
or later. An explicit `CHOKIDAR_USEPOLLING` value overrides automatic detection.

For manual testing without live reload, run `sh run_gui.sh --no-watch`.
It builds the frontend once and serves the compiled assets directly in the native
app, with both the Tauri watcher and the Vite development server disabled.
Restart the command to pick up edits. The normal launcher keeps live reload;
polling is a quota fallback and can cost more CPU, not a general memory optimization.

### Browser regressions in Chromium

Install Chromium for the opt-in browser suite:

```bash
cd apps/vesta-gui
npm ci
npx playwright install chromium
cd ../..
python3 build-scripts/quality_check.py --browser
```

Set `VESTA_TEST_CHROMIUM` to an absolute executable path to use an existing Chromium installation.
Playwright starts a local Vite server and loads the app with synthetic Tauri responses.
Run only the browser suite with `npm run test:browser` from `apps/vesta-gui`.
It covers narrow and RTL layout, Flashcards export, synchronization and alignment history,
translation errors and cancellation, transcription model selection and cancellation,
embedded bitmap PGS OCR and hardcoded video ROI OCR preview/save, Refine deck annotation,
declarative plugin installation/render/event/uninstall, Settings Diagnostics and support log recording,
offline OCR model download, AI Kill Switch enforcement, and shortcut persistence.
The browser suite compares invoked command names and top-level payload keys with registered Rust commands.
The separate Browser regressions workflow runs on relevant pull requests.
The suite saves screenshots and retains failure traces under
`apps/vesta-gui/node_modules/.cache/vesta-browser-tests/`.
Run the synthetic FFmpeg/APKG smoke test to validate real media and packages.

### Support logs

**Settings → Diagnostics** shows the last 200 support events from the current
Vesta session. The preview starts at launch and stays available before, during,
and after recording. It includes desktop command outcomes, workflow progress,
plugin operations, and file picker and drag-and-drop activity.

**Record** writes the events collected from that point to a local
`vesta-session-<timestamp>.jsonl` file. The first line contains the Vesta version,
OS, and architecture. Each subsequent line contains a timestamp, event kind,
and message. **Stop recording** flushes queued events. **Export logs** copies the
recording to a destination you choose. Diagnostics shows the resolved path and
can open its folder.

| Platform | Default folder |
|---|---|
| Linux | `$XDG_DATA_HOME/com.vesta.desktop/logs/support` (defaults to `~/.local/share/com.vesta.desktop/logs/support`) |
| macOS | `~/Library/Logs/com.vesta.desktop/support` |
| Windows | `%LOCALAPPDATA%/com.vesta.desktop/logs/support` |

## 2. Rust Engine and CLI Regression Suites

### Atomic Output and Staged Export Persistence

```bash
cargo test -p vesta-parser -p vesta-transcribe -p vesta-flashcards
```

- **Atomic file publication (`vesta-parser::persistence`)**: Injects failed writers, rejects read-only targets, verifies symlink and permission preservation on Unix, preserves existing `.apkg` archives after media streaming failures, and prevents cancelled transcription runs from publishing partial files.
- **Staged TSV media publication (`vesta-flashcards`)**: Verifies replacement via `.vesta-export-*` staging directories and `.<deck>.tsv.export.lock` locks, rollback after a failed TSV write or media swap, rejection of overlapping publishers, and cleanup after a failed initial export.
- **Scope boundary**: These are process-level failure tests. They do not simulate `SIGKILL` between filesystem renames or power loss across unjournaled filesystems.

### Audio Decoding, Hardware Probes, and Process Lifetimes

- **WAV decoding and FFmpeg extraction (`cargo test -p vesta-transcribe audio::tests`)**: Covers integer/float WAV downmix, truncated and non-finite sample rejection (preventing silent audio shortening that would shift timestamps), normalization through 32-bit PCM, and real FFmpeg conversion/segmentation. FFmpeg failures report exit status and the last 64 KiB of stderr while draining pipes to prevent deadlocks.
- **Hardware encoder fallback (`cargo test --locked -p vesta-flashcards`)**:
  - `software_retries_release_gpu_sessions_for_pending_clips`: Verifies that a failed hardware video encode releases its 3-session GPU permit before retrying on CPU while holding its general worker permit.
  - `generation_probes_hardware_once_and_keeps_the_original_source`: Verifies that video preparation reuses the encoder already probed by the generator rather than running duplicate probes within the same export.
- **Sync preview preparation (`cargo test --locked -p vesta-sync -p vesta-autosync -p vesta-transcribe`)**: Covers 16 kHz mono PCM WAV (`pcm_s16le`) preview generation, cache reuse (`cache_modified >= source_modified`), failed preview cleanup, external cloud STT synchronization without a local Whisper model, and rejection of text-only responses for alignment.

### Synchronization and Autosync Invariants

- **Anchor constraints (`vesta-autosync`)**: Reruns treat manual anchors as fixed constraints with a 15-second exclusion window around each manual point. A successful run replaces automatic anchors; an empty result preserves previous anchors.
- **Phrase onset refinement**: Uses Whisper token timestamps only when an unambiguous contiguous match of at least two normalized words is found; otherwise falls back to segment onset.
- **Authoritative history (`vesta-sync::SyncEngine`)**: Retains up to 100 anchor-edit snapshots (including mapper state and checked checkpoints). Add, update, delete, and grouped auto-sync replacements are reversible; no-op edits preserve the redo stack and new edits clear it.

### Headless CLI and MCP Verification

- **Headless CI job**: Compiles and tests all library and CLI crates without Node, Tauri system libraries, or GPU SDKs, verifying the default CPU dependency graph independently of desktop feature unification.
- **CLI subprocess tests (`cargo test -p vesta-cli -p vesta-flashcards-cli -p vesta-translate-cli -p vesta-transcribe-cli -p vesta-extract-cli -p vesta-ocr-cli -p vesta-sync-cli -p vesta-autosync-cli -p vesta-refine-cli`)**: Verify `--help` contracts, exit codes (`0` success, `1` runtime error, `2` usage error, `130` `SIGINT` cancellation), stdout/stderr separation, and preservation of existing output files on failure or `SIGINT`.
- **MCP protocol tests (`cargo test --locked -p vesta-mcp`)**: Connect a real stdio MCP client (`rmcp`), discover all 24 tool schemas (`get_configuration`, `inspect_subtitles`, `list_embedded_subtitles`, `extract_embedded_subtitle`, `preview_video_frame`, `preview_flashcards`, `generate_flashcards`, `batch_generate_flashcards`, `export_dueling_subtitles`, `merge_apkg`, `sync_subtitles`, `autosync_subtitles`, `inspect_deck`, `edit_deck_cards`, `refine_flashcards`, `ankiconnect`, `translate_subtitles`, `transcribe_media`, `ocr_subtitles`, `manage_local_models`, `get_job`, `cancel_job`, `list_plugins`, `call_plugin`), and verify path-root isolation, job cancellation, and server-side credential isolation.

### HTTP Contracts and Provider Links

`cargo test -p vesta-transcribe` exercises loopback HTTP requests for OpenAI JSON transcription, Groq translation, Deepgram, and AssemblyAI upload/create/poll, plus authorization failures and model-discovery capability filtering.

To probe external documentation and model-discovery URLs online (optional, not run in offline CI):

```bash
python3 build-scripts/check_provider_links.py > provider-links.json
```

---

## 3. Frontend, Localization, and Static Checks

```bash
python3 build-scripts/check_tauri_versions.py
python3 build-scripts/test_tauri_versions.py
```

- **Static AST pattern & UI contract checks (`npm run check:patterns` and `npm run check:ui` in `apps/vesta-gui`)**: Parse TypeScript and Svelte blocks to reject async `forEach` callbacks, async `Promise` executors, `debugger` statements, and layout/component contract violations; `python3 build-scripts/browser_ipc_contract.py --check` verifies Playwright mocked IPC payloads against all 109 registered Rust IPC commands (`test_browser_ipc_contract.py` unit-tests the checker).
- **Development CSS check (`npm run test:dev-css` in `apps/vesta-gui`)**: Starts ephemeral Vite servers, requests component CSS before component JavaScript, verifies scoped style output, and shuts down cleanly.
- **Mounted and workflow regression tests (`npm test` in `apps/vesta-gui`)**:
  - Persistent tab containers (`active` prop transitions without unmounting), keyboard shortcut scoping, and portal menu cleanup (`SpeechEngineSelector`, `SearchableSelect`, context menus).
  - Document undo/redo stacks across Synchronize (`sync_undo`/`sync_redo`), Revise (dual-column subtitle alignment and file swap history), Annotate (notes-only snapshots keyed by card ID), and Flashcards preview.
  - Clipboard integration via Tauri's `clipboard-manager` text API with fallback to `navigator.clipboard` in browser previews.
  - Command registry verification (`commandRegistry.test.js`), ensuring every literal IPC command invoked by the frontend is registered in `apps/vesta-gui/src-tauri/src/main.rs`.

### Localization Policy, Scorecard DB v3, and Git Hooks

Install the tracked Git hooks once per repository clone:

```bash
bash build-scripts/install-hooks.sh
```

- **Pre-commit / Pre-push hooks**: Check scorecard metrics and SQLite consistency as well as localization. Pre-commit reads the Git index and pre-push reads each outgoing commit snapshot, so unstaged source or dashboard fixes cannot hide stale commits. After changing source or tests, run `python3 build-scripts/generate_scorecard.py` and stage `docs/SCORECARD.md` together with the changes. After editing `scorecard/*.toml`, also run `python3 build-scripts/scorecard_db.py sync` and stage [`scorecard/scorecard.db`](../scorecard/scorecard.db). Pre-push checks these artifacts before frontend/native gates (`python3 build-scripts/test_git_hooks.py`).
- **Scorecard Relational DB v3 (`python3 build-scripts/scorecard_db.py`)**: Query [`scorecard/scorecard.db`](../scorecard/scorecard.db) instead of loading `scorecard/*.toml` directly:
  - `brief` — Single-shot session bootstrap summary (active milestone, latest audit run, open queue counts, triage count, top 5 `next` actions, coverage gaps).
  - `next` — Top unblocked open items ranked by priority and severity (`--limit`, `--kind bug|perf|debt|roadmap`).
  - `triage` — Open bugs needing triage (`--area`) with missing fields highlighted.
  - `roadmap` / `debt` / `history` — Inspect planned/active roadmap items, technical debt backlog, and recent `audit_runs` snapshots.
  - `search "<query>"` — FTS5 full-text search across all scorecard tables (alongside `summary`, `open`, `gaps`, `show <ID>`, and read-only `query "<SQL>"`).
  - `impact [--since origin/dev] [--run] [--playwright]` — Map modified files via [`scorecard/impact_map.toml`](../scorecard/impact_map.toml) to impacted features and targeted Cargo/Vitest/Playwright suites.
  - `sync` / `check` — Rebuild or verify `scorecard/scorecard.db` against `scorecard/*` catalogs (`test_scorecard.py` validates the pipeline).
- **Localization gate (`bash build-scripts/check-i18n.sh`)**: Verifies all 15 locale catalogs (`ar`, `de`, `en`, `es`, `fr`, `hi`, `it`, `ja`, `ko`, `nl`, `pl`, `pt`, `ru`, `tr`, `zh`; currently `1,456` keys in `en.json`). Blocks on missing keys, empty values, mismatched `{{placeholder}}` and `{placeholder}` tokens (`check-i18n.mjs` and `check_missing_translations.py`), and untranslated English strings (`same_as_english`) outside the explicit technical-term allowlist.

---

## 4. Security and Dependency Advisories

CI runs a dedicated `security` job against both checked-in lockfiles:

```bash
cargo install cargo-audit --locked --version 0.22.2
python3 build-scripts/audit_rust.py
(cd apps/vesta-gui && npm audit)
```

- **Vendored `deepmerge`**: `apps/vesta-gui/vendor/deepmerge` provides a checked-in MIT-licensed security fix for `GHSA-gcqx-w48m-w2h4` (preventing prototype poisoning via own data-property writes). `npm run test:merge` tests poisoning regressions and config merge compatibility.
- **Transitive GTK/Tauri advisories**: See [`MAINTENANCE.md`](MAINTENANCE.md#transitive-desktop-dependencies) for notes on `glib` (`RUSTSEC-2024-0429`) and D-Bus crate maintenance notices in the Tauri 2 / GTK3 dependency graph.

---

## 5. Performance and Hardware Smoke Checks

### Synthetic CLI & MCP Smoke Benchmark

```bash
cargo build --release -p vesta-flashcards-cli -p vesta-cli
python3 build-scripts/quality_smoke.py --profile release --samples 5
```

Generates a 20-second synthetic video (`fixture.mp4`), muxed MKV containers with embedded SRT (`with_subs.mkv`) and synthetic PGS bitmap (`pg_sub.mkv`), test subtitle tracks, and an ephemeral loopback mock HTTP server (`127.0.0.1:0` for OpenAI-compatible LLM/Vision/STT and AnkiConnect), then runs timed `preview` and `generate --format apkg` passes alongside end-to-end checks across `vesta-flashcards` (`info`, `preview --json`, TSV, `.mp4`/`.opus`/`.webp` + `--target-language` APKG, `dueling` `.ass`/`.srt`, `merge`, `batch`), `vesta-cli extract` (`--format stats`, `--list-tracks`, `--track`), `vesta-cli ocr` (bitmap PGS and hardcoded ROI), `vesta-cli sync --anchor`, `vesta-cli transcribe` (`models`, cloud STT), `vesta-cli autosync` (cloud-guided STT), `vesta-cli translate` (multi-tier failover, missing-cue repair, `--check-missing`, `--language-list`), `vesta-cli refine` (`inspect --query`, `edit`, `enrich --allow-partial`, `ankiconnect`), and a live `vesta-cli mcp` stdio JSON-RPC session (`initialize`, `tools/list` for all 24 tools, and tool calls), validating ZIP integrity, numbered media manifests, non-empty media files, and SQLite collection row counts. For full-film comparative benchmarks and native snapshot batching equivalence checks (`480` A/B runs), see [`BENCHMARK_STEPS.md`](BENCHMARK_STEPS.md), [`BENCHMARK_NATIVE.md`](BENCHMARK_NATIVE.md), and [`BENCHMARK_REPORT.md`](BENCHMARK_REPORT.md).

### Opt-In Vulkan GPU Inference Smoke

On a machine with a supported Vulkan GPU and an installed Whisper model:

```bash
cargo build -p vesta-transcribe-cli --features vulkan   # builds target/debug/vesta-transcribe
python3 build-scripts/gpu_smoke.py --device 'RX 7800 XT' --vad --output-dir /tmp/vesta-gpu-check
```

Verifies CPU execution, Vulkan backend selection (`Vulkan0`), CPU fallback when Vulkan devices are hidden, Silero VAD integration, valid bounded SRT output, and `SIGINT` cancellation after the first decoded segment without publishing a partial output file.

### Prompt Editor Scroll Benchmark

`CodeEditor.svelte` mirrors native textarea scroll offsets into clipped highlight and line-number viewports without rebuilding DOM nodes or measuring line heights on scroll events. To benchmark scroll frame times in the native development webview:

```bash
cd apps/vesta-gui
npm ci
npm run tauri -- dev --config '{"build":{"devUrl":"http://localhost:5175/scripts/editor-scroll-benchmark.html"}}'
```

Recorded reference baselines are stored in `docs/performance/editor-scroll-2026-10-23.json`, `docs/performance/editor-scroll-plain-textarea-2026-10-23.json`, and `docs/performance/accelerator-review-2026-11-02.json`.

---

## 6. Release Smoke Matrix (Installed Builds)

Automated unit and mocked-IPC tests do not certify native OS dialogs, file associations, WebKitGTK/GStreamer media decoding, physical GPU drivers, or authenticated cloud accounts. Before publishing a release, validate installed bundles on target platforms (Linux, Windows x64 and ARM64, and macOS Apple Silicon):

1. **First-run setup and persistence**: Complete onboarding, restart twice, and verify that language, media, and export defaults persist. Verify that unreadable or corrupt configuration files surface an error instead of silently resetting user data (see [`SETUP_TESTING.md`](SETUP_TESTING.md)).
2. **Flashcard export and Anki import**: Generate audio + snapshots, TSV, APKG, video clips, and a multi-episode merged APKG. Import into Anki and verify audio/video playback, snapshots, and word lookup links.
3. **Embedded and hardcoded subtitle extraction**: List and extract embedded text tracks with language/title metadata; preview and extract bitmap tracks (PGS/VobSub) and hardcoded video ROI regions using both local PaddleOCR v4 ONNX models and Vision LLM tiers (verifying offline OCR still works with the AI Kill Switch enabled).
4. **Media preview and sync**: Preview audio and video containers (verifying 16 kHz mono PCM WAV preparation and cache reuse), test byte-range seeking, run manual anchor retiming with undo/redo, and run Whisper-assisted Auto-Sync.
5. **Local and cloud transcription**: Run local Whisper on CPU and GPU (verifying CPU fallback when GPU is disabled or unavailable), test interrupted model downloads, and test cloud STT providers with cancellation.
6. **Translation and deck annotation**: Run multi-tier LLM translation and `.apkg`/`.tsv` refinement, testing rate-limit failover, checkpoint resume, and cancellation.
7. **System integration and updater**: Verify opening output files/folders in the system file manager, `.apkg` association with Anki, and the in-app updater flow on supported package formats (Windows `.exe` on x64/ARM64, Linux `.deb` and `.rpm`; macOS `.dmg` bundles are updated via the release page).

## Release performance

The Linux performance job runs independently of publishing, using the binaries
from the actual DEB and synthetic media. It uploads `vesta-performance-linux`
with JSON samples and Markdown. Windows builds report executable and installer
sizes per architecture. No user media, secrets or local paths enter the reports.

Linux x86_64 DEB and RPM builds use one private Whisper/GGML Vulkan
library. Run `bash build-scripts/build_shared_cli.sh` first, stage the CLI
sidecar as in the release workflow and build Tauri with
`VESTA_SHARED_WHISPER=1`, feature `vulkan` and `tauri.shared-whisper.conf.json`.
Both executables resolve `../lib/vesta/libvesta-whisper.so` relative to their
own directory. Keep these files together when repackaging (including Flatpak).
Run `bash build-scripts/check_shared_whisper.sh unpacked/usr` after extraction.
The performance report includes the linked library once. Standalone Cargo
builds retain static Whisper linkage by default.

Reproduce on Linux with FFmpeg (libass, libx264), DejaVu Sans and binutils:

```bash
cargo build --locked --release -p vesta-cli --features vulkan
python3 build-scripts/performance.py --samples 3 --model /path/to/en_PP-OCRv4_rec_mobile.onnx
```

The runner measures CLI startup via `--version`, preview, validated ten-note
APKG generation and optional OCR on ten burned-in English sentences. The
workflow fetches the catalog model and the runner checks its pinned SHA-256.
Download failure skips OCR with a warning. A digest mismatch fails the job.
CER and WER compare normalized alphanumeric text in sequence, excluding timing.
Each workload gets one warm-up and three timed processes. Peak RSS is the
median of per-run peaks sampled across the Linux process tree every ~10 ms.
Shared pages may be counted twice. Very short workloads omit RSS.

Reports in `target/performance` include ELF sections and estimated bytes of
identical SPIR-V modules in both binaries. Those bytes are already included
in the file sizes. The estimate excludes padding and compares module hashes.
Provide `--baseline previous/report.json` for local comparisons. The workflow
searches the last eight successful builds for a baseline. Schema, architecture
and profile must match. Warnings cover size growth over 5%, median time or
RSS growth over 20% (at least 5 ms for time), and OCR error increases above
one percentage point. Reproduce warnings on the same hardware before drawing
conclusions about small changes. No report is pushed to another repository.

### Developer-only export benchmark

Run `cargo run --release -p vesta --example vesta-benchmark -- target.srt native.srt video.mp4 output apkg`.
This Cargo example stays out of Tauri installers. Inspect duplicate dependencies
with `cargo tree --locked -p vesta -d` before changing shared versions.

### Release performance budget

The Linux job compares only matching profiles. Size increases above 5% and
time or RSS increases above 20% generate warnings. Set the repository variable
`VESTA_STRICT_PERFORMANCE=true` to fail the performance job on regression.
The job remains independent of installer publication and retains its report.
For local comparisons pass `--baseline previous/report.json --strict` to
`build-scripts/performance.py`. A first run establishes the baseline.
