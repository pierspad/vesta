# vesta-extract (`vesta-extract-cli`)

Command-line adapter for `vesta-extract`. It formats external SRT files and lists or extracts embedded text subtitles without loading the desktop application.

```bash
cargo build --release -p vesta-extract-cli

./target/release/vesta-extract --input movie.srt --format json
./target/release/vesta-extract --input movie.srt --format stats
./target/release/vesta-extract --input movie.srt --format summary
./target/release/vesta-extract --input movie.srt --format debug --output report.txt
```

| Format | Output |
|---|---|
| `json` | Structured subtitle records |
| `stats` | Counts, timing, duration, and word statistics |
| `summary` | Short file overview |
| `debug` | Detailed diagnostic representation |

Run `vesta-extract --help` for the authoritative option list. Licensed GPL-3.0-only.

## Embedded tracks

```bash
vesta-extract --input movie.mkv --list-tracks
vesta-extract --input movie.mkv --track 8 --output movie_en_8.srt
```

Discovery emits JSON with absolute stream indices. Extraction requires `--output`;
`--list-tracks` and `--track` are mutually exclusive. FFmpeg/ffprobe must be on
PATH, or supplied with `--ffmpeg /path/to/ffmpeg --ffprobe /path/to/ffprobe`.
Bitmap tracks require OCR and cannot be exported as text by this tool. Failed
extraction preserves an existing output; successful extraction replaces it atomically. Output files may not refer to the input file, including through a symlink or hard link.

## JSON-Lines mode (`--json`)

Pass `--json` with SRT formatting, `--list-tracks`, or `--track` to emit
JSON-Lines `progress` and terminal `result` events on `stdout` while keeping
`stderr` quiet:

```json
{"event":"progress","stage":"extracting","message":"Extracting subtitle track 8 from movie.mkv","percentage":0.0,"track":8}
{"event":"result","ok":true,"outcome":{"track":8,"output":"movie_en_8.srt"}}
```

On runtime error or Ctrl+C, the terminal line is
`{"event":"result","ok":false,"cancelled":<bool>,"error":"..."}` (exits `1` or
`130`).

See the [command-by-command CLI guide](../../docs/CLI.md) for examples, misuse
corrections and the current GUI/library coverage boundaries.
