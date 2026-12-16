// @vitest-environment happy-dom
import { expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import CardFiltersPanel from "$lib/test/fixtures/FilterPanelHarness.svelte";
vi.mock("$lib/stores/uiModeStore.svelte", () => ({ uiMode: { expertMode: true } }));
vi.mock("$lib/stores/pluginsStore.svelte", () => ({ pluginsStore: {
  enabledPlugins: [{ id: "sentence", name: "Sentence", version: "1", manifest: {
    extensions: [{ id: "text", type: "flashcards.filter", label: "Text" }],
  } }],
} }));
vi.mock("$lib/components/PluginRenderer.svelte", () => import("$lib/test/fixtures/FilterInput.svelte"));

it("preserves selected filters and typed text while the group is off", async () => {
  const target = document.createElement("div");
  document.body.append(target);
  const component = mount(CardFiltersPanel, { target });
  try {
    await tick();
    const master = target.querySelector<HTMLButtonElement>("button[aria-expanded]")!;
    const toggle = target.querySelector<HTMLButtonElement>('[data-extension] button[role="switch"]')!;
    toggle.click();
    await vi.waitFor(() => expect(target.querySelector("[data-sentence]")).not.toBeNull());
    const input = target.querySelector<HTMLInputElement>("[data-sentence]")!;
    input.value = "train";
    master.click();
    await tick();
    expect(input.closest("[hidden]")).not.toBeNull();
    master.click();
    await tick();
    expect(target.querySelector("[data-sentence]")).toBe(input);
    expect(input.value).toBe("train");
    expect(input.closest("[hidden]")).toBeNull();
    expect(toggle.getAttribute("aria-checked")).toBe("true");
  } finally { await unmount(component); target.remove(); }
});
