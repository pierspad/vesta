# vesta-resources

Set `VESTA_MAX_JOBS` to a positive integer before starting the process.
`capacity()` reads it once and caps it at available logical parallelism.
Missing, invalid and zero values use available parallelism. Existing per-engine
limits and explicit worker counts still apply within this ceiling.

- `Pool::Media` covers flashcard audio, video, individual and grouped snapshots,
  local transcription conversion, auto-sync sampling, PGS demux, bitmap rendering
  and burned-in frame extraction.
- `Pool::Inference` covers local OCR recognition, local async transcription and
  auto-sync Whisper inference. OCR reserves one slot per cue. Whisper reserves
  its configured thread count. Cloud requests retain provider limits.
- Each pool has its own capacity. A decoder can feed its OCR consumer with a
  capacity of one. A slot represents a job or requested inference thread.
  FFmpeg may use multiple threads internally. Processes have separate limits.
  Pool guards follow blocking jobs to completion. Waiting is cancellable.
  Low-level synchronous APIs leave scheduling to the caller.

`ModelCache::new(ttl)` retains one model per cache. `load` serializes construction
and returns an Arc. Failed loads never replace a good entry. Exclusive reuse
requires the previous client to have released its handle. A background thread
checks for idle entries every TTL and exits when the cache empties.
A model still in use survives expiry. The last check can keep it resident for
up to one additional interval after its last client exits.

- File-backed OCR verifies the SHA-256 digest on each open and shares one Tract
  plan for known exports for 120 seconds. Unverified models bypass the cache.
- Transcription and auto-sync reuse a CPU Whisper context for 60 seconds for
  files up to 160 MiB. The key checks canonical path, size, modification time
  and file identity (Unix device, inode and change time, or creation time
  elsewhere). The caller creates fresh decoding state. GPU and larger models
  bypass the cache. Use atomic replacement when updating a model.

Run `cargo test --locked -p vesta-resources` for contention and expiry tests.
To measure setup with local models, set `VESTA_TEST_ONNX` and `VESTA_TEST_WHISPER`
and run `cargo test --locked --release -p vesta-ocr -p vesta-transcribe --lib measure_model_reuse -- --ignored --nocapture`.

On Linux the cache reaper checks host `MemAvailable` every five seconds while
a cache is populated. It releases idle models early below 5% of total RAM
(capped at 512 MiB). Active users retain their models. This host signal does
not measure GPU or container limits. Missing counters preserve TTL expiry.

## Local Whisper admission

Set `VESTA_RAM_MIB` and/or `VESTA_VRAM_MIB` to positive integer MiB
before startup to limit simultaneous local transcription and auto-sync
inference on any OS. Each process accounts for model file size plus a
256 MiB workspace estimate, with decoded audio added to RAM. GPU jobs also
reserve the model and workspace estimate in VRAM. A job larger than the
budget runs alone in that pool. Missing, invalid or zero settings disable
the respective budget. Waiting is cancellable. These estimates govern
concurrency, not hard allocation limits. They exclude retained caches,
other applications, OCR, and audio preparation before inference.
