# Vesta desktop app

Tauri 2 desktop interface for the Vesta subtitle and flashcard toolchain. The frontend uses Svelte 5, TypeScript, Vite, and Tailwind CSS; native commands live in `src-tauri`.

```bash
npm ci
npm run check
npm test
npm run tauri -- dev
```

Build the production frontend with `npm run build`, or the complete desktop bundle with `npm run tauri -- build`.

Node.js 22.12+ is required. Install the native dependencies listed in the
[root README](../../README.md#building-from-source) before starting Tauri.

## Runtime map

`src/App.svelte` loads tabs lazily and keeps them mounted. `src/lib/stores`
holds workflow state; `src/lib/services` wraps native IPC/HTTP (`pluginClient.ts`
for declarative plugins, `tauriHttp.ts` for HTTP); `src/lib/config`
holds provider catalogs and persisted preferences. Tab-specific subpanels and
helpers live under modular subdirectories (`src/lib/tabs/extract/`,
`src/lib/tabs/flashcards/`, `src/lib/tabs/sync/`, `src/lib/tabs/plugins/`,
`src/lib/tabs/refine/`, `src/lib/tabs/settings/`, `src/lib/tabs/transcribe/`,
`src/lib/tabs/translate/`), and declarative plugin widget renderers/runtime live
under `src/lib/components/plugin-renderer/` alongside `PluginRenderer.svelte` and
`PluginsTab.svelte`. `src-tauri/src/commands` adapts GUI requests across 109
registered Tauri IPC commands to the workspace libraries and plugin runtime. The
desktop process also owns loopback media streaming and opening exported files
through system associations.

In **Settings → STT** (`WhisperSettingsPanel.svelte`), `whisperModelsStore.svelte.ts`
consumes `transcribe_addons_status` to display the **Hardware & Benchmark
Recommendation** card (`whisperBenchRecommendation.ts`): it automatically reads
`whisper-bench-telemetry.json` (`schema_version: 1`) cached by `whisper-bench` in
Vesta's Whisper models directory, supports manual `.csv`/`.json` benchmark import
(stored under `whisper-bench-telemetry` with clear support), and falls back to
live `get_system_diagnostics` hardware detection when no benchmark data is present.

Use **Extract subtitles** for text tracks embedded in MKV/MP4 containers, or to preview and OCR bitmap subtitle tracks (PGS, VobSub, DVB, XSUB) and burned-in video ROI regions (`#hardcoded-roi-panel`) via downloaded offline PaddleOCR v4 ONNX models (`ocrModelsStore`) and/or configured Vision LLM tiers (Vision LLM tiers respect the AI Kill Switch, while cached local OCR models keep offline OCR available).
The onboarding wizard awaits durable persistence before reloading. Generation
uses source snapshots directly in audio/snapshot-only exports and reports FFmpeg preparation progress for
video clips. Export filenames open the saved file; the adjacent folder button
opens its directory. `.apkg` opening requires an Anki file association.

From the repository root, run `python3 build-scripts/quality_check.py --desktop --smoke`.
See [architecture](../../docs/ARCHITECTURE.md), [quality gates](../../docs/QUALITY.md)
and [maintenance notes](../../docs/MAINTENANCE.md) for test scope and limitations.

## Frontend workflow boundaries

`src/lib/tabs/FlashcardsTab.svelte` and `TranscribeTab.svelte` compose controls,
settings and desktop event subscriptions. They delegate execution to
`src/lib/workflows`:

- `flashcardSeries.ts`: episode configuration, sequential generation, totals,
  package merging and final import. Output choices are captured for the run.
- `flashcardGeneration.ts`: single generation, response mapping and cleanup.
- `flashcardFileDiscovery.ts`: best-effort companion discovery, capped at four
  concurrent requests with deterministic ordering and deduplication.
- `transcription.ts`: endpoint readiness, credential resolution, local-only
  options and sequential failover. Cancellation suppresses retries and late results.
- `transcriptionResources.svelte.ts`: reactive backend/model/VAD discovery;
  version checks prevent older requests overwriting newer state or disposed tabs.

Workflows inject IPC and callbacks so their error, cancellation and partial-success
paths can be tested in Node without a desktop window or provider charges.
The suite also mounts selected Svelte components in happy-dom to verify DOM event
and mount/unmount lifecycle behavior; native Tauri IPC remains outside these tests.
`TranscriptionSegmentsPanel.svelte` owns only live transcript presentation and
scrolling; path and timestamp transformations live in pure utilities.

Keep UI-specific dialogs, keyboard handling and element references in components.
Put execution policy in workflows and payload/format transformations in utilities.
The existing Rust engines remain responsible for actual media processing.

## Shared UI and startup state

`LanguageSelect.svelte` uses the shared language catalog and `SearchableSelect`;
language labels and Anki note names remain separate concerns. Generated language
note types preserve the `_Vesta` suffix. `EmptyStatusLabel.svelte` supplies the
same empty-media/subtitle indication across panels. Translation renders its
preview before a file is loaded; simple mode uses batch size 15 and resume overlap
2, preserving expert values for later use.

Transient notifications use `snackbarStore.svelte.ts` and the single `Snackbar`
in `App.svelte`: at least 1700 ms for info/success, 3500 ms for warnings and
5000 ms for errors, with extra time for long messages. Notifications queue,
coalesce duplicates, and pause during pointer/keyboard interaction or when the
window is hidden. Queued errors take priority, and the bounded queue discards
lower-priority notifications first. Use panel state for errors that must remain
available after the notification disappears.

`asyncControl.svelte.ts` supplies action locks and stale-response guards. A lock
is held until both work and cancellation have settled; late completions cannot
unlock the next run. Local Whisper inference, model downloads and removal share
a resource lock. `requirementFeedback.svelte.ts` owns the existing brief missing
requirement highlight, including timer cleanup. Clipboard writes report success
only after acceptance; denied cuts preserve the selection.

**Experimental → Try without saving** reuses the first-run UI without persistence
or downloads. **Restart setup** persists preferences and downloads selected
resources. Quick Setup prepares Whisper Small, Silero VAD, PaddleOCR v4 Mobile (when offline OCR is selected), missing FFmpeg/FFprobe
and language fonts; Custom Setup lets the user choose the model, manage offline OCR models, or disable local
transcription. Both show download sizes, installation progress, retry failed
downloads while reusing installed components, and offer a first activity after
verification. The selected local model is also written into the transcription
tier. The app waits for durable settings before reloading into the chosen tab. See the
[setup and installer guide](../../docs/SETUP_TESTING.md).

## Logs and updates

`supportLogStore.svelte.ts` buffers frontend diagnostics and forwards sanitized
entries to native support-log commands; `SupportLogsPanel` exposes saving and
copying the log path. Keep credentials out of messages at their source.

`updateCheckerStore.svelte.ts` checks the latest stable GitHub release. Native
`commands/updates.rs` independently resolves the official installer, checks its
SHA-256 digest and opens it through the OS. Windows, DEB and RPM use this path;
managed/portable installations expose their manager or release-page guidance.
Development builds and prereleases are not an installer-update smoke test.


## Export controls

The note-type picker in the footer is a compact searchable control; the closed
value shows the actual note name and the open menu distinguishes automatic
subtitle-language selection from manual types. It retains the shared selector
and accessible label. APKG merge controls appear only for multiple episodes with
an effective APKG export. TSV series always export separate episode files and
can include both snapshot and video fields. See the
[TSV import contract](../../docs/modules/vesta-flashcards.md#tsv-media-and-note-types).

The shared flashcard engine also batches eligible nearby WebP snapshots in Rust,
with individual extraction fallbacks and per-card progress. There is no Python
runtime dependency. See [architecture](../../docs/ARCHITECTURE.md) and
[native quality benchmark](../../docs/BENCHMARK_NATIVE.md).
