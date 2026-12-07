import { invokeCommand as invoke } from "$lib/services/tauriClient";
import { recordSupportEvent } from "$lib/utils/supportLog";

/**
 * Local replacement for `@tauri-apps/plugin-http`'s `fetch`, backed by the
 * Rust `http_fetch` command (see apps/vesta-gui/src-tauri/src/commands/net.rs).
 *
 * That plugin brings in a second independent reqwest/hyper/rustls stack
 * alongside the one already linked by the workspace (used by vesta-translate):
 * since they are different major versions, Cargo doesn't unify them, doubling
 * dozens of crates in the lockfile just for these few HTTP requests (update
 * checks, LLM model discovery). The Rust command reuses the workspace client
 * and enforces the same host allowlist that previously lived in
 * `capabilities/default.json`.
 *
 * The API mirrors the subset of the Fetch API already used in the codebase
 * (status/ok/url/headers.get/json/text), so call sites stay nearly identical
 * to before.
 */

export interface TauriFetchOptions {
  method?: string;
  headers?: Record<string, string>;
  body?: string;
  /** "follow" (default) or "manual" to read Location without following it. */
  redirect?: "follow" | "manual";
  /** Request timeout in ms (Rust-side default: 15000). */
  timeoutMs?: number;
  /**
   * Set when `url` comes from an explicit user configuration (custom/local
   * endpoint in Settings) rather than a hardcoded host: bypasses the static
   * whitelist on the Rust side (see `allow_custom_host` in net.rs). Scheme
   * remains restricted to http/https.
   */
  allowCustomHost?: boolean;
}

export interface TauriFetchResponse {
  ok: boolean;
  status: number;
  url: string;
  headers: { get(name: string): string | null };
  text(): Promise<string>;
  json(): Promise<unknown>;
}

interface HttpFetchResult {
  status: number;
  url: string;
  headers: [string, string][];
  body: string;
}

export async function fetch(
  url: string,
  options: TauriFetchOptions = {},
): Promise<TauriFetchResponse> {
  const result = await invoke<HttpFetchResult>("http_fetch", {
    req: {
      url,
      method: options.method ?? "GET",
      headers: options.headers ? Object.entries(options.headers) : [],
      body: options.body,
      redirect: options.redirect ?? "follow",
      timeoutMs: options.timeoutMs,
      allowCustomHost: options.allowCustomHost ?? false,
    },
  });

  recordSupportEvent("http.response", `${result.status}`);

  const headerMap = new Map(
    result.headers.map(([name, value]) => [name.toLowerCase(), value]),
  );

  return {
    ok: result.status >= 200 && result.status < 300,
    status: result.status,
    url: result.url,
    headers: { get: (name: string) => headerMap.get(name.toLowerCase()) ?? null },
    text: async () => result.body,
    json: async () => JSON.parse(result.body),
  };
}
