# vesta-transcribe (`vesta-transcribe-cli`)

Headless command-line interface for converting audio or video into SRT subtitles.

```bash
cargo build --release -p vesta-transcribe-cli
./target/release/vesta-transcribe --help
```

GPU feature flags are forwarded to `vesta-transcribe`: `vulkan`, `cuda`, `rocm`, and `sycl`.

With `run --json`, stdout emits one JSON-Lines object per progress update followed
by exactly one terminal result object while keeping stderr quiet:

```json
{"event":"progress","stage":"transcribe","message":"Transcribing...","percentage":50.0}
{"event":"result","ok":true,"outcome":{"output_path":"movie.srt","subtitle_count":42,"detected_language":"en"}}
```

On failure, the terminal line is `{"event":"result","ok":false,"cancelled":false,"error":"..."}`
and the process exits `1`. Ctrl+C emits the terminal object with `"cancelled":true`
and exits `130`. Argument parsing errors still use clap's usual stderr output
and exit `2`.

Cancellation is checked before publishing the SRT. Once synchronous publication
has started, it completes atomically and the command may report success even if
Ctrl+C arrives during that final write. A failed write preserves the previous file.

See the [command-by-command CLI guide](../../docs/CLI.md) for examples, misuse
corrections and the current GUI/library coverage boundaries.
