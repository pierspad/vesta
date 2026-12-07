# vesta-translate (`vesta-translate-cli`)

Command-line tool for translating SRT subtitle files using AI/LLM APIs.

## Installation

### From source

From the repository root:

```bash
cargo install --locked --path cli/vesta-translate-cli
```

The desktop executable also dispatches `vesta translate ...`. Build the standalone
binary (`vesta-translate`) with `cargo build --locked --release -p vesta-translate-cli`;
this does not require Tauri. See the [unified CLI guide](../../docs/CLI.md).

## Usage

```bash
# Basic usage (language required, config.toml read from the working directory)
vesta-translate --input movie.srt --language it

# Custom config path and output file
vesta-translate -i movie.srt -l es -c my-config.toml -o movie.es.srt

# Check a translated file for missing subtitles or line count mismatches
vesta-translate -i movie.srt --check-missing movie.it.srt

# List supported language codes
vesta-translate --language-list

# Emit JSON-Lines progress and completion events on stdout (quiet stderr)
vesta-translate -i movie.srt -l it -c config.toml -o movie.it.srt --json
```

With `--json`, stderr progress and retry diagnostics are suppressed and stdout
emits JSON-Lines `progress` (`stage`: `"translating"`, `current_batch`,
`total_batches`, `eta_seconds`) and terminal `result` events (also supported
with `--language-list` and `--check-missing`):

```json
{"event":"progress","stage":"translating","message":"Batch 1/4","percentage":25.0,"current_batch":1,"total_batches":4,"eta_seconds":12.5}
{"event":"result","ok":true,"outcome":{"output":"movie.it.srt","total_subtitles":100,"translated_subtitles":100,"missing_ids":[]}}
```

On failure or Ctrl+C in `--json` mode, the terminal event sets `"ok":false`
with `"cancelled":<bool>` and `"error":"..."`.

Ctrl+C stops in-flight requests, exits 130, and leaves the last completed
translation batches at the output path so a later run can resume. Choose an
output path distinct from the input; symlink aliases are rejected before any
provider request. `--check-missing` exits 0 only when every subtitle is present
with matching line counts; an absent or incomplete translation exits 1.

## Configuration

Create a `config.toml` file in the working directory. Providers are organized in
**tiers**: within a tier, entries are used round-robin; when every entry in a
tier hits a rate limit or quota error, translation automatically fails over to
the next tier. CLI and GUI share the same failover scheduler in `vesta-translate`.

```toml
[translation]
batch_size = 25
resume_overlap = 2

[output]
filename_pattern = "{input_name}.{language}.srt"

# Tier 1: primary providers, tried first
[[tiers]]
[[tiers.entries]]
provider = "google"
model = "gemini-3.8-flash"
api_key = "${GOOGLE_API_KEY}"
rpm = 15

[[tiers.entries]]
provider = "groq"
model = "llama-3.3-70b-versatile"
api_key = "${GROQ_API_KEY}"
rpm = 30

# Tier 2: fallback once Tier 1 is exhausted
[[tiers]]
[[tiers.entries]]
provider = "local"
model = "llama3.2"
```

`${VAR_NAME}` placeholders are expanded from environment variables (loaded
from a `.env` file if present, e.g. via `GOOGLE_API_KEY=AIza...`).

## License

GPL-3.0-only
