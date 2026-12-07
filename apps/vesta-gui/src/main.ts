import { supportLogStore } from "$lib/stores/supportLogStore.svelte";
import { installSupportLogging, recordSupportEvent } from "$lib/utils/supportLog";
import { mount } from "svelte";
import "./app.css";
import { hydrate as hydrateVestaConfig } from "$lib/config/vestaConfig";

installSupportLogging();
recordSupportEvent("app.start", "Vesta started");
void supportLogStore.initialize();

import { installExternalLinks } from "$lib/utils/externalLinks";
installExternalLinks(document, error => console.error("[ExternalLink]", error));

// Prevent WebKit from handling dropped files (triggers GStreamer errors).
// Only intercept OS file drops (dataTransfer contains "Files").
// Must use capture phase to intercept before WebKit's native media handling.
for (const evt of ["dragenter", "dragover", "drop"] as const) {
  document.addEventListener(
    evt,
    (e) => {
      if ((e as DragEvent).dataTransfer?.types?.includes("Files")) {
        e.preventDefault();
        e.stopPropagation();
      }
    },
    { capture: true },
  );
}

try {
  // Hydrate the vesta_config.json cache BEFORE importing App.svelte.
  // Many stores (aiStore, ankiStore, uiModeStore, i18n, ...) are module-level
  // singletons -- their `$state(vestaConfig.getItem(...))` runs when the
  // module is *imported*, not when the component mounts. With a static
  // `import App from "./App.svelte"` at the top of the file, App's entire
  // module graph would be evaluated before this `await` (static imports are
  // hoisted and executed before the current module body), reading an empty
  // cache. The dynamic import below ensures App and all its stores are
  // evaluated only after the cache has been hydrated.
  await hydrateVestaConfig();
  // Load the initial language dictionary (on-demand chunk) before mounting,
  // so the first paint is already in the right language. The dynamic import
  // below evaluates i18n AFTER config hydration (see above).
  const { initI18n } = await import("$lib/i18n");
  await initI18n();
  const { default: App } = await import("./App.svelte");

  const app = mount(App, {
    target: document.getElementById("app")!,
  });
  // @ts-ignore
  window.__app = app;
} catch (e: any) {
  console.error("[MountError]", e);
  const message = e instanceof Error ? `${e.message}\n${e.stack || ""}` : String(e);
  const errorDisplay = document.createElement("pre");
  errorDisplay.style.cssText = "color:red;padding:2em;white-space:pre-wrap";
  errorDisplay.textContent = `MOUNT ERROR: ${message}`;
  document.body.replaceChildren(errorDisplay);
}

export default {};
