# vesta-plugins

The [v1 plugin contract](../PLUGINS.md) is shared by desktop and headless hosts.
Deserialize a manifest as `manifest::PluginManifest`, then call `validate()`
before selecting an entry command. Use `manifest::normalize_plugin_scopes` to
canonicalize declared permissions. Unknown scopes fail closed.

The crate provides JSON-RPC request, response and error types. Pass
`MAX_PLUGIN_RPC_LINE_BYTES` to `read_bounded_rpc_line` to limit responses
to 4 MiB including the newline. A framing error ends the session.
Hosts retain responsibility for user consent, lifecycle decisions, cancellation
and enforcing permissions when dispatching requests.

## Runtime

Use `runtime::PluginRuntimeManager::ensure_running` after obtaining user
consent. Supply an optional `Arc<dyn PluginHost>` for notifications. The
desktop adapter forwards these to Tauri and checks media paths before display.
The runtime owns startup, bounded I/O, requests, timeouts and shutdown.
A dropped or timed-out filter interrupts its process. Call `stop_plugin`
when disabling a plugin. MCP keeps a separate single-session adapter.
