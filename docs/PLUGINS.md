# Vesta Plugin System Specification & SDK Contract (v1)

Vesta provides an external plugin architecture allowing developers to extend Vesta with custom workflows and capabilities. Plugins are standalone repositories that communicate with Vesta over **JSON-RPC 2.0 via standard input/output (stdio)**.

Plugins **never write native GUI code**. Instead, they describe their user interface using a declarative schema of standard Vesta widgets. Vesta handles all rendering, accessibility, theming, RTL support, localized language names, bundled flag icons, native tooltips, and keyboard interaction.

---

## First plugin in five minutes

From the repository root, use a fresh directory with Python 3 installed.

```sh
python3 docs/plugin-sdk/vesta_plugin.py init my-plugin --id my-plugin
python3 docs/plugin-sdk/vesta_plugin.py validate my-plugin
python3 docs/plugin-sdk/vesta_plugin.py test my-plugin
python3 docs/plugin-sdk/vesta_plugin.py package my-plugin my-plugin.zip
```

Install the ZIP from Plugins, review the requested permissions, enable it and open its tab.
Use the generated example to test an event before adding external dependencies.
The smoke test executes the plugin process. Only run it on code you trust.

### Recovery and compatibility

Close all instances first. Run `VESTA_SAFE_MODE=1 vesta` on Linux or set
`$env:VESTA_SAFE_MODE = '1'` in PowerShell before starting Vesta. This blocks
plugin process startup without changing installed packages, preferences or data.
Disable the problematic plugin, close the app and unset the variable before restarting.
On macOS, invoke the executable inside the application bundle from the same shell.

Manifest `apiVersion` must be the integer `1`. The plugin release version is separate.
Older hosts reject unknown scopes. Use `vesta:cli:ocr` if OCR is the only CLI workflow
needed. The legacy `vesta:cli` permission grants every allowed CLI workflow.
A scope restricts the host bridge only. An external executable still has the user's
operating system privileges. Review source code before granting access.

```python
@plugin.on_initialize
def ready(params):
    if plugin.can_run_cli("ocr"):
        pass  # Enable the optional OCR action in your render handler.

@plugin.on_shutdown
def close():
    pass  # Release short-lived resources without calling the host.
```

Shutdown is best effort. The host waits up to 500 ms. Save user changes as they happen.

## Neutrality & Security Disclaimer

> **Important Notice:**
> Vesta provides a generic extension mechanism only. No third-party plugins are bundled, endorsed, or officially recommended.
> External plugins execute local child processes with the user's host permissions. Users are solely responsible for reviewing the source code, security, and legality of any third-party plugins they choose to install.

---

## Table of Contents

1. [Architecture & Boundaries](#1-architecture--boundaries)
2. [Plugin Anatomy & Manifest](#2-plugin-anatomy--manifest)
3. [Lifecycle & Installation](#3-lifecycle--installation)
4. [JSON-RPC 2.0 Communication Protocol](#4-json-rpc-20-communication-protocol)
5. [Host Context & RPC Methods (Vesta → Plugin)](#5-host-context--rpc-methods-vesta--plugin)
6. [Notifications & Host Requests (Plugin → Vesta)](#6-notifications--host-requests-plugin--vesta)
7. [Declarative Widget & Property Catalog](#7-declarative-widget--property-catalog)
8. [Dynamic UI Operations (Patching)](#8-dynamic-ui-operations-patching)
9. [MCP Server Integration (`vesta-mcp`)](#9-mcp-server-integration-vesta-mcp)
10. [Permissions & Security Model](#10-permissions--security-model)
11. [Developing with the Python SDK](#11-developing-with-the-python-sdk)
12. [Manual Testing & Verification](#12-manual-testing--verification)

---

## 1. Architecture & Boundaries

Plugins are decoupled from Vesta's internal frontend (Svelte) and backend (Rust/Tauri) implementation details:
- A plugin does not import any Vesta packages or depend on Vesta's internal source tree.
- A plugin only speaks JSON-RPC 2.0 over `stdin`/`stdout` and emits declarative JSON widget trees or incremental patches.
- Vesta exposes application-level capabilities (unified 58-language catalog with bundled SVG flags, localized language names in Vesta's active locale, native OS path pickers, `AppTooltip` hover tooltips, `Expert Mode` filtering, and Flashcards tab handoff) purely through declarative widget properties.
- **Forward Compatibility**: As long as Vesta preserves the v1 JSON-RPC and Declarative Widget Contract documented here, Vesta's internal UI, styling, and Rust core can be refactored or redesigned without breaking existing plugins.

---

## 2. Plugin Anatomy & Manifest

A plugin repository must contain a `vesta-plugin.json` manifest at its root:

```json
{
  "id": "study-helper",
  "name": "Study Helper",
  "version": "1.0.0",
  "apiVersion": 1,
  "description": "A demonstration plugin showing declarative UI, counters, and events",
  "author": "Example Developer",
  "entry": {
    "command": ["python3", "main.py"],
    "os": {
      "windows": ["python", "main.py"]
    }
  },
  "permissions": ["network"],
  "tab": {
    "title": "Counter",
    "icon": "puzzle"
  },
  "settings": [
    {
      "id": "apiKey",
      "label": "Demo API Key",
      "type": "password",
      "description": "Optional API key for external service demonstration",
      "defaultValue": "",
      "link": {
        "label": "Get Demo Key",
        "url": "https://example.com/api-keys"
      }
    }
  ]
}
```

### Manifest Fields

| Field | Type | Required | Description |
|---|---|---|---|
| `id` | `string` | **Yes** | Unique identifier (`^[a-zA-Z0-9_-]+$`, max 64 chars). Path separators and dots are prohibited. |
| `name` | `string` | **Yes** | Display name (max 100 chars). |
| `version` | `string` | **Yes** | SemVer version string (e.g. `1.0.0`). |
| `apiVersion` | `number` | **Yes** | Must be `1` for the v1 runtime. |
| `description` | `string` | No | Short description of the plugin. |
| `longDescription` | `string` | No | Extended description formatted as Markdown or plain text. |
| `author` | `string` | No | Author or organization name. |
| `homepage` | `string` | No | Official project website or documentation URL. |
| `repository` | `string` | No | Source code repository URL (GitHub, GitLab, etc.). |
| `readme` | `string` | No | Inline documentation/README text. If omitted, Vesta automatically reads `README.md` from the plugin root directory if present. |
| `entry` | `object` | **Yes** | Process execution command: `command: string[]` and optional `os: { windows?, macos?, linux? }` overrides. |
| `icon` | `string` | No | Custom plugin icon/image. Supports named monochrome icons (`"puzzle"`, `"film"`, `"search"`), relative image files inside the plugin root (`"icon.svg"`, `"icon.png"`, `"icon.webp"`, `"assets/logo.svg"`, max 512 KB), or direct `data:image/...` / `https://` URIs. Rendered across plugin cards, inspect dialogs, and embedded headers. |
| `permissions` | `string[] \| object` | No | Requested permissions (e.g. `["network"]` or `{ "scopes": ["network"] }`). |
| `tab` | `object` | No | Visual metadata for the plugin header/card: `{ title: string, icon?: string, settingsScreen?: string }`. Supports named icons or relative image files identical to top-level `icon`. |
| `settings` | `array` | No | Optional declarative configuration fields editable in Vesta's quick settings modal. Plugins may also implement a rich `"settings"` screen directly. |

---

### Native tab extensions

API v1 plugins may opt into host-defined positions in Expert mode. Installed plugins must be enabled. Each extension is initially off and loads its own declarative screen only when opened. Existing plugins need no changes.

| Type | Host position | Additional access |
|---|---|---|
| `flashcards.panel` | Flashcards, above Card Filters | UI only |
| `translate.panel` | Translate, above options | UI only |
| `transcribe.panel` | Transcribe, above options | UI only |
| `synchronize.panel` | Synchronize, below sync status | UI only |
| `flashcards.filter` | Flashcards, inside enabled Card Filters | Requires `flashcards:read` |

```json
{
  "permissions": ["flashcards:read"],
  "extensions": [
    {"type":"flashcards.filter", "id":"contains", "label":"Keep matching sentences"}
  ]
}
```

The extension ID is also the render screen name. IDs are unique per plugin and contain 1–64 ASCII letters, digits, underscores or hyphens. Labels are nonempty and limited to 100 UTF-8 bytes. Use screen-specific UI notifications. The host renders standard widgets inside a bounded region. Plugins cannot inject JavaScript or change unrelated native controls through this API.

After native filters and sentence joining, the desktop host calls `flashcards.filter` in display order for each selected filter. It sends at most 256 active rows per call, with a 30-second response timeout. Preview, bilingual export and deck generation run independently. Keep the filter deterministic and avoid side effects. IDs are positions in the current run. They are not Anki note IDs.

```json
{"jsonrpc":"2.0","id":7,"method":"flashcards.filter","params":{"id":"contains","locale":"en","expertMode":true,"language":"en","values":{"term":"train"},"sentences":[{"id":2,"text":"The train arrived."}]}}
```

```json
{"jsonrpc":"2.0","id":7,"result":{"results":[{"id":2,"include":true}]}}
```

The study language may be null. Values are from this extension's own controls. The host sends no media paths, Anki collection or translations in the sentence payload. This permission controls the host API only. Plugins are local processes, not sandboxed. Missing, duplicate, malformed or foreign decisions stop the operation. Later filters never receive previously excluded lines. Cancelling generation during a filter callback or reaching its timeout terminates the current plugin process. In-memory state and other outstanding requests in that process are lost. The next invocation starts a new process.

The [sentence filter example](plugin-sdk/examples/sentence-filter/main.py) and [manifest](plugin-sdk/examples/sentence-filter/vesta-plugin.json) implement case-insensitive substring matching. Copy both files and [vesta_plugin.py](plugin-sdk/vesta_plugin.py) into one folder, then run `python3 vesta_plugin.py test . --screen contains` from that folder. Register a callback with `@plugin.on_flashcards_filter("contains")`. It receives sentences, language and values and returns one boolean per sentence in input order.

## 3. Lifecycle & Installation

### Resolution & Sources
Keep the source in any local folder or in a separate Git repository, with
`vesta-plugin.json` at its root. Vesta installs a copy. Edit the source and
update the plugin from Vesta to refresh the installed copy.

Users can install a plugin by supplying:
1. **GitHub repository**: `https://github.com/{owner}/{repo}`. Automatically resolves to the archive tarball.
2. **GitLab repository**: `https://gitlab.com/{owner}/{repo}`.
3. **Direct archive**: `https://.../plugin.tar.gz` or `.zip`.
4. **Local folder**: `/absolute/path/to/plugin` or `~/path/to/plugin` or `file:///path/to/plugin` via the **Local Folder** picker. Build artifacts and local secrets (`.git`, `node_modules`, `__pycache__`, `.venv`, `.env`, `.notes`) are excluded automatically when copying.
5. **Git clone fallback**: If HTTP archive downloads fail, Vesta falls back to `git clone --depth 1`.

### Pre-installation Inspection & Permission Confirmation
Vesta extracts the plugin to a temporary staging folder, reads and validates `vesta-plugin.json`, and displays a confirmation banner presenting the plugin name, author, version, description, and list of required permissions. The user must explicitly confirm before the plugin is installed.

### Updates

**Check for updates** in Plugins checks the latest published GitHub release
for enabled plugins installed from a GitHub repository. Stable release tags
use `vX.Y.Z`. The app's automatic update preference also controls the initial
check when opening Plugins. A check only displays available versions.
Use the update action on a card to install its offered tag. For a local plugin,
the update action copies the current contents of the original folder again,
even if the manifest version is unchanged. Vesta does not watch the folder
for edits. Archive URLs and pinned branches can be refreshed manually from
their original source.
Updates preserve the installed plugin's `data/` directory and reject a changed
plugin ID or newly requested permission scopes. Review expanded permissions
through the installation inspection flow.

### Storage & Safety Limits
- Plugins are stored in `<data_dir>/vesta/plugins/installed/<plugin_id>/`. Here `<data_dir>` is `${XDG_DATA_HOME:-$HOME/.local/share}` on Linux, `~/Library/Application Support` on macOS, and `%APPDATA%` on Windows.
- Plugin data directory: `<data_dir>/vesta/plugins/installed/<plugin_id>/data/`.
- Registry file: `<data_dir>/vesta/plugins/plugins.json`.
- Maximum unpacked archive size: 100 MB.
- Symlinks, hardlinks, and relative path traversal (`..`, `/`) inside archives are strictly rejected.

---

## 4. JSON-RPC 2.0 Communication Protocol

Plugins execute as a child process with standard streams connected:
- **`stdin`**: Vesta sends JSON-RPC 2.0 requests and notifications (newline-delimited JSON).
- **`stdout`**: Plugin writes responses and notifications (newline-delimited JSON).
- **`stderr`**: Plugin diagnostic logs; captured by Vesta's runtime logger.

Every message must be a single line of valid JSON terminated by `\n`.

---

## 5. Host Context & RPC Methods (Vesta → Plugin)

Vesta automatically injects host environment properties (`locale`, `expertMode`, `dataDir`, `settings`, `permissions`, `host`) into lifecycle and UI calls so plugins can adapt without querying internal state.

### `initialize`
Called immediately after spawning the plugin process. Vesta also exposes `VESTA_PLUGIN_ID`, `VESTA_API_VERSION`, `VESTA_DATA_DIR`, `VESTA_PLUGIN_SCOPES` (comma-separated permission scopes), and `VESTA_DOWNLOADS_DIR` (when `"filesystem:downloads"` is declared) as child process environment variables.
- **Params**:
  ```json
  {
    "apiVersion": 1,
    "dataDir": "/path/to/plugin/data",
    "locale": "en",
    "expertMode": false,
    "settings": { "apiKey": "secret..." },
    "permissions": {
      "scopes": ["network", "filesystem:downloads"],
      "downloadsDir": "/home/user/Downloads"
    },
    "host": {
      "vestaVersion": "1.3.0",
      "platform": "linux",
      "capabilities": [
        "footer",
        "card",
        "pagination",
        "mediaPlayer",
        "pathPreviewModal",
        "pathClearable",
        "settingsReload"
      ]
    }
  }
  ```
- **Result**: `{"status": "ok"}`

### `render`
Requests the declarative UI tree for a given screen (e.g. `"main"` or `"settings"`).
- **Params**:
  ```json
  {
    "screen": "main",
    "params": {},
    "locale": "it",
    "expertMode": true
  }
  ```
- **Result**:
  Returns a `root` widget tree plus optional `footer` (`{ left?, center?, right? }` widget arrays), `scrollTop` (`boolean`), and `snackbar`:
  ```json
  {
    "root": {
      "type": "column",
      "children": [...]
    },
    "footer": {
      "left": [{ "type": "text", "text": "Ready", "variant": "muted" }],
      "right": [{ "type": "button", "id": "btn_run", "label": "Run", "variant": "primary" }]
    },
    "scrollTop": false,
    "snackbar": { "message": "Loaded!", "type": "info" }
  }
  ```

### `event`
Dispatched whenever the user interacts with a widget (clicking a button, pressing `Enter` in an input with `submitAction`, changing a `checkbox`, `select`, `pagination`, `languageSelect`, `pathInput`, or `segmented` control, or clicking a `list` item action). Modifying `checkbox`, `select`, `pagination`, `languageSelect`, `pathInput`, or `segmented` widgets emits `type: "change"` with the updated value in `values[widgetId]`.
- **Params**:
  ```json
  {
    "screen": "main",
    "widgetId": "btn_do_search",
    "type": "click",
    "values": {
      "search_languages": "it",
      "search_query": "Inception",
      "search_tmdb_id": "27205"
    },
    "locale": "it",
    "expertMode": true
  }
  ```
- **Result**:
  Returns a new UI tree (`{ "root": ... }`), an incremental patch (`{ "patch": ... }`), or an object with optional `footer`, `scrollTop`, `screen`, and `snackbar`:
  ```json
  {
    "root": { ... },
    "footer": { "right": [...] },
    "scrollTop": true,
    "snackbar": { "message": "Saved successfully!", "type": "success" }
  }
  ```

### `shutdown`
Requests graceful termination before closing, disabling, updating, or uninstalling.
- **Params**: `{}`
- **Result**: `{"status": "ok"}`

---

## 6. Notifications & Host Requests (Plugin → Vesta)

### `ui.update` (Notification)
Pushes an updated UI screen or an incremental patch asynchronously:
```json
{"jsonrpc": "2.0", "method": "ui.update", "params": {"screen": "main", "patch": {"values": {"counter": 5}}}}
```

### `ui.notify` (Notification)
Displays a standard toast notification in Vesta:
- `level`: `"info"` | `"success"` | `"warn"` | `"error"`
- `msg`: String message
```json
{"jsonrpc": "2.0", "method": "ui.notify", "params": {"level": "success", "msg": "Action completed successfully!"}}
```

### `vesta.log` (Notification)
Sends a structured diagnostic log entry to Vesta's **Support Logs** recorder (Settings → Diagnostics → Support logs) without displaying a user toast. Any output written by the plugin child process to `stderr` is also captured automatically under `plugin:log`.
- `level`: `"debug"` | `"info"` | `"warn"` | `"error"`
- `msg`: String message (automatically redacted by Vesta's support log scrubber)
```json
{"jsonrpc": "2.0", "method": "vesta.log", "params": {"level": "info", "msg": "Searching OpenSubtitles for query='pulp fiction' (lang=en)"}}
```

### `ui.progress` (Notification)
Updates progress on long operations:
- `id`: string
- `value`: number (0-100)
- `label`: string
```json
{"jsonrpc": "2.0", "method": "ui.progress", "params": {"id": "op1", "value": 45, "label": "Processing items..."}}
```

### `ui.getValues` (Request from Plugin → Vesta)
Queries the latest interactive values snapshot recorded by the host for a screen (populated from `render` parameters or the most recent dispatched `event`, including under `vesta-mcp`'s `call_plugin`):
- **Request**:
  ```json
  {"jsonrpc": "2.0", "id": 10, "method": "ui.getValues", "params": {"screen": "main"}}
  ```
- **Response from Vesta**:
  ```json
  {"jsonrpc": "2.0", "id": 10, "result": {"values": {"counter_name": "Sample", "step": 5}}}
  ```

File output widgets provide actions to copy the path, open the file, and open its containing folder.

### `vesta.openInFlashcards` (Notification)
Instructs Vesta to switch to the **Flashcards** tab prefilled with media and subtitle paths:
```json
{"jsonrpc": "2.0", "method": "vesta.openInFlashcards", "params": {"videoPath": "/path/to/media.mp4", "subtitlePath": "/path/to/media.srt", "subtitleLanguage": "en"}}
```

`subtitleLanguage` is optional provider metadata (ISO language code). An explicit per-episode note type takes precedence; otherwise provider metadata takes precedence over content inference, conservative filename suffixes, and the study-language default. Bare `HI` filename tags indicate hearing-impaired subtitles and never select Hindi; use metadata, content, `hin`, or `hi-IN` for Hindi.

### `vesta.openInSynchronize` (Notification)
Opens **Synchronize** with the downloaded subtitle and optional matching video. Vesta queues handoffs while synchronization is busy and asks before replacing a loaded session.
```json
{"jsonrpc": "2.0", "method": "vesta.openInSynchronize", "params": {"subtitlePath": "/path/to/media.srt", "videoPath": "/path/to/media.mp4"}}
```

### `vesta.cli` (Request from Plugin → Vesta)
Executes one of Vesta's headless CLI workflow commands (`flashcards`, `translate`, `transcribe`, `sync`, `autosync`, `refine`, `extract`, `ocr`) using the bundled `vesta-cli` / `vesta` executable.
- **Required permission scope**: `"vesta:cli:<command>"` or `"vesta:cli"` in `vesta-plugin.json` (`permissions`). Requests without this scope fail with JSON-RPC error `-32003`.
- **Allowed `command` values**: `"flashcards"`, `"translate"`, `"transcribe"`, `"sync"`, `"autosync"`, `"refine"`, `"extract"`, `"ocr"` (`"mcp"` and unknown commands are rejected with `-32602`).
- **Parameters**:
  - `command`: string (required, one of the 8 workflow operations above)
  - `args`: `string[]` (optional, default `[]`, max 256 items)
  - `timeoutSecs`: integer (optional, default `120`, clamped to `1..=1800`)
- **Output & Cancellation**: `stdout` and `stderr` are each bounded to 4 MiB (`truncated: true` if capped), and any in-flight CLI subprocess is terminated automatically if the plugin is stopped or disabled. Note: under `vesta-mcp`'s headless `call_plugin`, `vesta.cli` returns `-32601` because MCP clients call Vesta's native MCP tools directly.
- **Request**:
  ```json
  {
    "jsonrpc": "2.0",
    "id": 11,
    "method": "vesta.cli",
    "params": {
      "command": "flashcards",
      "args": ["preview", "--target", "/path/to/media.srt", "--json"],
      "timeoutSecs": 60
    }
  }
  ```
- **Response from Vesta**:
  ```json
  {
    "jsonrpc": "2.0",
    "id": 11,
    "result": {
      "exitCode": 0,
      "ok": true,
      "stdout": "{\"cards\":[...]}",
      "stderr": "",
      "truncated": false
    }
  }
  ```

---

## 7. Declarative Widget & Property Catalog

Every widget in the UI tree is a JSON object with a `type` property. Interactive widgets possess an `id` that maps to their entry in the screen's `values` dictionary.

### Universal Widget Properties
All widgets accept the following optional properties:
- `id?: string`: Unique widget identifier used in events, value binding, and patching.
- `hidden?: boolean`: If `true`, the widget is not rendered.
- `expertOnly?: boolean`: If `true`, Vesta automatically hides the widget in standard mode and reveals it when the user enables **Expert Mode** in the sidebar.
- `tooltip?: string`: Displays a styled Vesta `AppTooltip` on mouse hover or keyboard focus.
- `flex?: number`: Flex grow/shrink weight when placed inside a `row` (e.g. `flex: 3` vs `flex: 1`).
- `width?: string | number`: Explicit width inside a `row` (e.g. `"w-48"` or `240`).

### Complete Widget Reference

| Widget `type` | Description | Supported Properties |
|---|---|---|
| `column` | Vertical flex container | `gap?: number \| string`, `children: WidgetNode[]` |
| `row` | Horizontal flex container | `gap?: number \| string`, `align?: "start" \| "center" \| "end" \| "between"`, `separator?: "or"`, `children: WidgetNode[]` |
| `card` | Glass-styled card container | `title?: string`, `subtitle?: string`, `icon?: string`, `accent?: "purple" \| "indigo" \| "cyan" \| "emerald" \| "amber" \| "blue" \| "orange"`, `children?: WidgetNode[]` |
| `text` | Paragraph or status text | `text: string`, `variant?: "normal" \| "muted" \| "danger" \| "warning" \| "success"`, `size?: "sm" \| "base" \| "lg"` |
| `heading` | Section heading | `text: string`, `level?: 1 \| 2 \| 3 \| 4`, `icon?: string` |
| `textInput` | Text input field | `id: string`, `label?: string`, `labelIcon?: string`, `labelTooltip?: string`, `placeholder?: string`, `defaultValue?: string`, `icon?: string`, `submitAction?: string`, `emptyWarning?: string`, `hint?: string \| { text?, link? }`, `link?: { label, url }` |
| `textArea` | Resizable multiline input | `id: string`, `label: string`, `placeholder?: string`, `defaultValue?: string`, `rows?: number`, `maxLength?: number`, `disabled?: boolean`, `readOnly?: boolean` |
| `passwordInput`| Password / API key field | `id: string`, `label?: string`, `labelIcon?: string`, `labelTooltip?: string`, `placeholder?: string`, `defaultValue?: string`, `icon?: string`, `submitAction?: string`, `emptyWarning?: string`, `hint?: string \| { text?, link? }`, `link?: { label, url }` |
| `numberInput` | Numeric input field | `id: string`, `label?: string`, `min?: number`, `max?: number`, `step?: number`, `defaultValue?: number` |
| `select` | Styled dropdown select | `id: string`, `label?: string`, `options: Array<{ label, value }>`, `defaultValue?: string` (emits `"change"` event) |
| `segmented` | Sub-navigation pill bar | `id: string`, `label?: string`, `options: Array<{ value, label, icon?, badge?, tooltip? }>`, `defaultValue?: string` |
| `pathInput` | Native OS file/folder picker | `id: string`, `label?: string`, `placeholder?: string`, `defaultValue?: string`, `pickerType?: "file" \| "folder"`, `clearable?: boolean`, `compact?: boolean`, `defaultDir?: "downloads"`, `filters?: Array<{ name, extensions }>`, `drop?: boolean`, `dropHint?: string` (supports `PathPreviewModal` expansion) |
| `languageSelect` | Unified searchable language picker | `id: string`, `label?: string`, `scope?: "all" \| "core"`, `codes?: string[]`, `names?: "both" \| "english" \| "native"`, `showFlags?: boolean`, `defaultValue?: string` (ISO-639-1 code, e.g. `"en"`, `"it"`), `placeholder?: string`, `tooltip?: string` |
| `checkbox` | Toggle checkbox | `id: string`, `label: string`, `defaultValue?: boolean`, `tooltip?: string` (emits `"change"` event) |
| `button` | Action button | `id: string`, `label: string`, `icon?: string`, `variant?: "primary" \| "secondary" \| "danger" \| "settings" \| "accent" \| "success" \| "flashcards" \| "synchronize"`, `status?: "attention" \| "ready"`, `placement?: "header" \| "body"`, `disabled?: boolean`, `tooltip?: string`, `disabledTooltip?: string`, `disabledFocus?: string`, `requiresAny?: string[]` |
| `link` / `externalLink` | External hyperlink | `label: string`, `url: string`, `icon?: string` (opens in system browser via Tauri opener) |
| `list` | Rich item list with actions | `reserveImage?: boolean`, `imageAspect?: "square" \| "poster" \| "wide"`, `layout?: "list" \| "grid"`, `items: Array<{ id, title, subtitle?, badge?, language?, meta?, image?, primaryAction?, actions?: Array<{ id, label, variant?, icon?, iconOnly?, tooltip? }> }>` |
| `table` | Responsive data table | `headers: string[]`, `rows: Array<Array<string \| number>>` |
| `image` | Static image | `src: string`, `alt?: string`, `width?: number`, `height?: number`, `aspect?: "auto" \| "square" \| "poster" \| "wide"`, `fit?: "contain" \| "cover"` |
| `mediaPlayer` | Inline video or audio player | `src?: string`, `kind?: "video" \| "audio"`, `poster?: string`, `title?: string`, `caption?: string`, `loop?: boolean`, `muted?: boolean`, `height?: number \| string` |
| `pagination` | Page navigation bar | `id: string`, `page?: number`, `totalPages?: number`, `totalItems?: number`, `pageSize?: number`, `disabled?: boolean` (emits `"change"` event) |
| `progress` | Progress bar | `value: number`, `max?: number`, `label?: string` |
| `fileOutput` | File path card with copy/open/open-folder | `path: string`, `label?: string` |
| `divider` | Horizontal separator | `expertOnly?: boolean` |
| `settings` | Embedded configuration card | `fields: PluginSettingField[]` |

### Interactive Field & List Features
1. **Keyboard `Enter` Submission (`submitAction`)**:
   Setting `submitAction: "btn_do_search"` on a `textInput` or `passwordInput` instructs Vesta to automatically trigger `"btn_do_search"` when the user presses `Enter` inside that field. If `submitAction` is omitted, pressing `Enter` dispatches an `event` with `type: "submit"` and `widgetId: <input_id>`.
2. **TMDB and IMDb Logos & Label Tooltips (`icon: "tmdb" | "imdb"`, `labelTooltip`)**:
   When a `textInput` or `passwordInput` sets `icon: "tmdb"` or `icon: "imdb"`, Vesta renders the vector badge next to the field's label above the input (e.g. `[TMDB Logo] ID`) with a hover tooltip (`labelTooltip`, defaulting to `"TMDB ID"` or `"IMDb ID"`).
3. **Automatic Localized Language & Flag Rendering in Lists (`item.language`)**:
   When a `list` item includes `language: "en"` (or any ISO language code such as `"it"`, `"ja"`, `"pt-br"`), Vesta automatically resolves the bundled country flag SVG (`/flags/*.svg`) and formats the full language name in Vesta's currently selected application language (e.g., `[🇬🇧] Inglese` when Vesta is in Italian, or `[🇬🇧] English` when Vesta is in English), prepending it to the item's `subtitle` and `meta` fields.

### Multiline input and file selection

A `textArea` keeps Enter for newlines. Edited text is included in the `values` of subsequent actions. Use the Python helper `TextArea("notes", "Notes", rows=5, maxLength=2000)`.

For a native file picker with drag and drop, use `PathInput("subtitle", label="Subtitle", pickerType="file", drop=True, filters=[{"name": "Subtitles", "extensions": ["srt"]}])`. A drop accepts one path over that field and checks the configured extension. The plugin receives a `change` event with the path and should validate its contents before processing. Use `dropHint` for custom help. Folder pickers also support `default_dir="downloads"` (`defaultDir: "downloads"`), `clearable` (true by default for non-compact folder pickers), `compact=True` for tight layouts (such as inside a sticky `footer`), and an expand button that opens `PathPreviewModal` to inspect or edit long paths.

Use `fileOutput` to present a generated file with an Open action, or `MediaPlayer(src, kind="video" | "audio")` to embed inline video/audio playback directly inside a plugin screen (Vesta automatically allowlists local media paths in `src` and `poster`). Use `Card(children, title=..., accent=...)` for grouped glass sections, `Pagination(id, page=..., total_pages=..., total_items=...)` for paged result navigation, and `Footer(left=..., center=..., right=...)` with `Response(root, footer=..., scroll_top=...)` to render a sticky bottom action bar.

### Button guidance

Buttons can declare action guidance through the SDK's `Button` builder:

- `requiresAny` lists input widget IDs. Vesta keeps the action unavailable until
  at least one listed value is populated and applies the same rule to Enter
  submissions that target the button.
- `disabledTooltip` explains an explicit `disabled: true` state. `tooltip` is
  the ordinary hint and remains available while required inputs are empty.
- `disabledFocus` names a focusable widget in the same screen. Activating a
  blocked action focuses that widget without sending an event to the plugin.
  Use it to guide users to a missing credential or a setup action.
- `variant: "settings"` gives setup actions a distinct style and focus outline.
  `status: "attention" | "ready"` adds an indicator. Provide a tooltip that
  describes what the indicator means.

Use `emptyWarning="Add an API key to enable search."` to describe a blank field.
A `PasswordInput` shows an amber indicator by its label and keeps the
description available to assistive technology. A `TextInput` displays the
message below the field. Pass localized text as you would for a field label.

Use `Button(..., variant="settings", icon="settings")` for plugin settings.
Vesta places this action at the right of the title bar by default. Use
`placement="body"` to opt out or `placement="header"` for other title bar actions.
Set `tab.settingsScreen` in the manifest to the screen rendered by the
plugin. The installed card's Settings action then opens that same screen.
The host keeps manifest-generated settings for plugins that use them.

To navigate from one screen to another, return `screen` with the new
`root` in the event result. Use the same screen ID in `render` so the host's
Back button can reload the previous screen. Ordinary updates on the current
screen leave history unchanged.

When a blocked action declares `disabledFocus`, Vesta focuses the target
and pulses its amber outline twice. Reduced-motion preferences keep the
focus change and suppress the pulse. Buttons without a guidance target are
natively disabled when blocked, including actions gated by `requiresAny`.


`LanguageSelect(..., codes=["en", "it", "ja"], names="both")` filters the
host catalog to the listed codes in that order. `scope` chooses `all` or
`core`, `names` accepts `both`, `english`, or `native`, and `showFlags=False`
hides flags. The field value remains a language code in every display mode.

Use `Row(..., separator="or")` for alternative inputs. The host places the
localized separator between visible children, including when Expert mode changes.

Plugins remain responsible for validating action parameters in their handlers.

Set `reserveImage: true` on a list to keep a thumbnail slot for every item, `imageAspect` (`"square" | "poster" | "wide"`) to control thumbnail aspect ratio, and `layout="grid"` for responsive multi-column cards (`ListWidget(..., image_aspect="poster", layout="grid")`). Standalone `Image` widgets support `aspect` (`"auto" | "square" | "poster" | "wide"`) and `fit` (`"contain" | "cover"`).
Set an item's `primaryAction` to one of its action IDs to make its card
activate that action by mouse or keyboard.

### Icon registry

Use `variant: "flashcards"` or `variant: "synchronize"` for handoff buttons matching
the amber Flashcards and cyan Synchronize workspace colors. Their icons inherit
the action color, including hover and keyboard focus states.

Use `variant: "accent"` for a cyan action, `variant: "success"` for an emerald confirmation action, and `variant: "danger"` with
`icon: "trash"` for clearing content.

Widgets supporting `icon` accept standard monochrome vector icon names (plus `"tmdb"` and `"imdb"` vector logos):
- Navigation & Files: `"search"`, `"folder"`, `"file"`, `"globe"`, `"external"`
- Media & Badges: `"film"`, `"subtitles"`, `"download"`, `"sparkles"` / `"cards"`, `"tmdb"`, `"imdb"`
- Controls & Actions: `"settings"`, `"key"`, `"info"`, `"check"`, `"refresh"`, `"trash"`, `"clear"`, `"save"`

---

## 8. Dynamic UI Operations (Patching)

Return `root` with `patch.values` to replace the widget tree and explicitly
reset specific fields. Other edited values are preserved. When both are
present, the replacement tree supplies the structure and the patch supplies
only the value overrides. For example, after removing a saved credential,
return the refreshed list and set its password field to an empty string.


Instead of retransmitting the entire UI hierarchy on every small update, a plugin can emit or return an incremental `PluginPatch`:

```json
{
  "patch": {
    "values": {
      "counter_name": "Updated Counter",
      "step": 2
    },
    "setProps": {
      "btn_increment": { "disabled": false, "label": "Add +2" },
      "status_box": { "variant": "muted" }
    },
    "visibility": {
      "warning_banner": false,
      "success_message": true
    },
    "insert": {
      "parentId": "main_column",
      "index": 1,
      "node": {
        "type": "text",
        "id": "new_notice",
        "text": "Notice: Count reached threshold."
      }
    },
    "remove": {
      "id": "old_temporary_message"
    },
    "move": {
      "id": "action_panel",
      "newParentId": "bottom_row",
      "newIndex": 0
    }
  }
}
```

---

## 9. MCP Server Integration (`vesta-mcp`)

Vesta's Model Context Protocol server (`cli/vesta-mcp`) can inspect and interact with installed plugins over the same v1 JSON-RPC contract (using the default platform `<data_dir>/vesta/plugins` directory or `--plugins-dir <PATH>`):
- **`list_plugins`**: Reads `plugins.json` and returns public metadata (`id`, `name`, `version`, `description`, `enabled`, `permissions`) for all installed plugins. Plugin settings and credentials are never exposed to MCP clients.
- **`call_plugin`**: Spawns an enabled plugin (resolving OS-specific `entry.os` command overrides when present), initializes it with its configured data directory, and dispatches either a `render` request (when `widget_id` is omitted) or an `event` request (when `widget_id` is provided), returning the declarative JSON response.

---

## 10. Permissions & Security Model

External plugins execute untrusted code on the user's host machine. Vesta enforces security boundaries:
- **Explicit confirmation**: Every plugin inspects its manifest and prompts the user with the list of permissions prior to installation.
- **Directory containment**: Plugin installation and archive extraction occur within `<data_dir>/vesta/plugins/installed/<id>`; path traversal (`../`) and symlinks are blocked.
- **Permission Declarations**:
  - `network`: Allows outbound HTTP/API requests.
  - `filesystem:downloads`: Allows reading/writing to the user's Downloads folder.
  - `flashcards:read`: Allows explicitly enabled sentence filters to receive target text.
  - `vesta:cli`: Allows invoking Vesta's headless CLI workflows (`flashcards`, `translate`, `transcribe`, `sync`, `autosync`, `refine`, `extract`, `ocr`) via `vesta.cli`.
- **Plugin credentials**. Each plugin stores its own credentials in its settings or data directory; Vesta does not provide or persist a shared credential vault (`sharedCredentials` is not supported). A local plugin process still runs with the user's OS permissions and may have access to other files or environment variables. Install plugins only from sources you trust.

---

## 11. Developing with the Python SDK

[Subtitles](https://github.com/vesta-learning/subtitles-veplugin) is a complete example
of a plugin maintained in its own repository. It demonstrates settings,
credential guidance, native widgets, and integration with Vesta Flashcards.

Vesta includes a zero-dependency Python SDK helper (`vesta_plugin.py`) located under `docs/plugin-sdk/`.

### Available Builders and Runtime Methods

- **Widget Builders**: `Column`, `Row`, `Card`, `Heading`, `Text`, `TextInput`, `TextArea`, `PathInput`, `PasswordInput`, `NumberInput`, `Select`, `Segmented`, `LanguageSelect`, `Checkbox`, `Button`, `Link`, `ExternalLink`, `ListWidget`, `Table`, `Image`, `MediaPlayer`, `Pagination`, `Progress`, `FileOutput`, `Divider`, `Settings`. All builders accept universal properties (`id`, `hidden`, `expertOnly`, `tooltip`, `flex`, `width`) via keyword arguments (`Card`, `MediaPlayer`, and `Pagination` also accept `visible=False` as a shorthand for `hidden=True`).
- **Response & Layout Helpers**:
  - `Footer(left=None, center=None, right=None)` — returns a sticky footer bar dictionary omitting empty/`None` slots.
  - `Response(root, *, footer=None, screen=None, snackbar=None, patch_values=None, scroll_top=False)` — returns a structured UI response dict for `render` and `event` handlers.
- **`VestaPlugin` Methods**:
  - `@plugin.on_initialize`, `@plugin.on_render(screen="main")`, `@plugin.on_event(widget_id=None, *, prefix=None)` (supports exact widget IDs, prefix matching via `prefix="select_"`, and `"*"` fallback)
  - `plugin.load_state(filename="state.json", default=None)` and `plugin.save_state(data, filename="state.json")` (atomic JSON state persistence under `plugin.data_dir`)
  - `plugin.notify(msg, level="info")`, `plugin.log(msg, level="info")`, `plugin.progress(id, value, label="")`, `plugin.update_ui(screen="main", root=None, patch=None, footer=None)`
  - `plugin.open_in_flashcards(video_path, subtitle_path, subtitle_language="")` and `plugin.open_in_synchronize(subtitle_path, video_path="")`
  - `plugin.get_values(screen="main") -> dict`
  - `plugin.run_cli(command, args=None, timeout_secs=None, parse_json=False) -> dict` (requires a matching command scope or `"vesta:cli"`; when `parse_json=True` and `ok` is true, parses JSON `stdout` into `result["json"]`)
  - Runtime properties updated automatically across RPC calls: `plugin.locale`, `plugin.expert_mode`, `plugin.data_dir`, `plugin.downloads_dir` (from `permissions.downloadsDir` or `VESTA_DOWNLOADS_DIR`), `plugin.scopes` (from `permissions.scopes` or `VESTA_PLUGIN_SCOPES`), `plugin.host` (`vestaVersion`, `platform`, `capabilities`), and `plugin.settings`.

```python
from vesta_plugin import VestaPlugin, Column, Heading, Text, TextInput, Button

plugin = VestaPlugin()

@plugin.on_render("main")
def render_main(params):
    return Column([
        Heading("Hello from Python!", level=1),
        Text("Type something below:"),
        TextInput("user_input", label="Your Name", defaultValue="Explorer"),
        Button("btn_greet", label="Say Hello", variant="primary")
    ])

@plugin.on_event("btn_greet")
def handle_greet(screen, widget_id, event_type, values):
    name = values.get("user_input", "friend")
    plugin.notify(f"Hello, {name}!", level="success")
    return Column([
        Heading(f"Greetings, {name}!", level=1),
        Text("Welcome to Vesta Plugins.")
    ])

if __name__ == "__main__":
    plugin.run()
```

---

## 12. Manual Testing & Verification

### Headless CLI Scaffolding & Validation

`vesta_plugin.py` includes a built-in CLI for scaffolding new plugins, validating `vesta-plugin.json`, and running a headless JSON-RPC smoke test (`initialize` -> `render` -> widget tree validation -> `shutdown`) without launching the desktop app:

```bash
# Scaffold a new ready-to-run plugin directory
python3 docs/plugin-sdk/vesta_plugin.py init ./my-plugin --id my-plugin --name "My Plugin"

# Validate vesta-plugin.json against the v1 manifest contract
python3 docs/plugin-sdk/vesta_plugin.py validate ./my-plugin

# Run a headless stdio JSON-RPC smoke test and validate the returned widget tree
python3 docs/plugin-sdk/vesta_plugin.py test ./my-plugin
```

### Interactive GUI Verification

1. Start Vesta in development mode:
   ```bash
   cd apps/vesta-gui && npx tauri dev
   ```
2. Open the **Plugins** tab in the sidebar.
3. Switch the install bar to **Local Folder** and select a plugin generated with the SDK, or choose **Repository URL** and paste `https://github.com/vesta-learning/subtitles-veplugin` for the first-party Subtitles example.
4. Click **Install Plugin**, review the manifest and requested permissions, and click **Confirm & Install**.
5. Click **Open** on the installed plugin card (or use the 2x2 action icons to update, view details, open settings, or uninstall).

### Install the Python SDK locally

From the repository root in an activated virtual environment:

```bash
python -m pip install ./docs/plugin-sdk
vesta-plugin init demo
vesta-plugin validate demo
vesta-plugin test demo
vesta-plugin package demo demo.zip
```

The package command validates the manifest without executing the plugin.
By default it includes only the manifest, `main.py` and `vesta_plugin.py`.
For a custom layout, list **all** other files explicitly with repeated
`--file` arguments relative to the plugin directory. Use forward slashes.
The manifest is always included. Existing ZIP files are never overwritten.
Inspect the ZIP and test the extracted directory before distributing it.

## Local provider workflows (Python SDK 1.1)

Install the SDK as above. The separate `vesta-workflow` command runs
trusted plugins directly from their directories. It does not install plugins,
use the desktop registry, or alter the native provider selectors.

Add `"providers": ["translate"]` to a manifest and put this example in
`main.py` next to the SDK module. Replace the sample transformation with a
translation engine to use it for real translations.

```python
from vesta_plugin import VestaPlugin

plugin = VestaPlugin()

@plugin.on_provider("translate")
def sample(text, options):
    return text.upper()

if __name__ == "__main__":
    plugin.run()
```

With a plugin ID of `my-plugin`, save the following as `recipe.json`:

```json
{"version":1,"steps":[{"plugin":"my-plugin","kind":"translate","options":{"language":"it"}}]}
```

```bash
vesta-workflow catalog ./demo
vesta-workflow run recipe.json --plugin ./demo --input input.txt > result.txt
vesta-workflow schema manifest
vesta-workflow schema workflow
```

Catalog reads metadata without starting processes. Repeat `--plugin` for
each trusted directory. Review every recipe and its options before running
it. A recipe names providers by ID and cannot supply an executable.
The first step may use `ocr` or `transcribe` to receive an absolute file path,
or `translate` to receive UTF-8 text. All later steps receive the preceding
text through `translate`. The host validates all 1–16 steps before execution.
No credentials are required by the protocol. Avoid secrets in recipes.

Each step runs a fresh process with a temporary data directory, a restricted
environment, a 120-second deadline (override with `--timeout SECONDS`) and
4 MiB JSON line limits. The host calls `initialize`, then `provider.run` with
`kind`, `input` and `options`, then `shutdown`. Return a string from the
decorator callback. The wire result is `{"text":"..."}`. Host UI and CLI
requests are unavailable. These processes still have local OS permissions.
Only the final UTF-8 result goes to stdout. Failures return a nonzero status.

The generated [manifest schema](plugin-sdk/manifest.schema.json) and
[workflow schema](plugin-sdk/workflow.schema.json) describe structural
constraints. Use `vesta-plugin validate` for permission and extension checks.
Regenerate the two files with the schema commands after contract changes.
