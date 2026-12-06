// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { SvelteMap } from "svelte/reactivity";
import CodeEditor from "./CodeEditor.svelte";
const instances: ReturnType<typeof mount>[] = [];
afterEach(async () => {
  for (const instance of instances.splice(0)) await unmount(instance);
  document.body.replaceChildren(); vi.unstubAllGlobals(); vi.restoreAllMocks();
});
async function render(wrap = false) {
  let nextId = 0;
  const frames = new Map<number, FrameRequestCallback>();
  vi.stubGlobal("requestAnimationFrame", vi.fn((callback: FrameRequestCallback) => {
    frames.set(++nextId, callback); return nextId;
  }));
  vi.stubGlobal("cancelAnimationFrame", vi.fn((id: number) => frames.delete(id)));
  const flushFrames = async () => {
    const pending = [...frames.values()]; frames.clear();
    for (const callback of pending) callback(0);
    await tick();
  };
  const target = document.createElement("div"); document.body.append(target);
  instances.push(mount(CodeEditor, { target, props: {
    value: Array.from({ length: 200 }, (_, i) => `"key${i}": ${i},`).join("\n"),
    language: "jsonc", wrap,
  } }));
  await tick(); await flushFrames();
  return { target, frames, flushFrames, textarea: target.querySelector("textarea")! };
}
it("coalesces scrolling without replacing highlighted text or measuring line layout", async () => {
  const { target, textarea, frames, flushFrames } = await render();
  const highlighted = target.querySelector(".code-editor-content > div")!;
  const gutter = target.querySelector(".code-editor-lines > div")!;
  const token = highlighted.querySelector("span")!;
  const layout = vi.spyOn(HTMLElement.prototype, "offsetHeight", "get");
  textarea.scrollTop = 120; textarea.scrollLeft = 16;
  textarea.dispatchEvent(new Event("scroll"));
  textarea.scrollTop = 240; textarea.scrollLeft = 32;
  textarea.dispatchEvent(new Event("scroll"));
  expect(frames.size).toBe(1); await flushFrames();
  expect(highlighted.parentElement!.scrollTop).toBe(240);
  expect(highlighted.parentElement!.scrollLeft).toBe(32);
  expect(gutter.parentElement!.scrollTop).toBe(240);
  expect((highlighted as HTMLElement).style.transform).toBe("");
  expect(highlighted.querySelector("span")).toBe(token);
  expect(layout).not.toHaveBeenCalled();
  textarea.value = '"updated": true';
  textarea.dispatchEvent(new Event("input", { bubbles: true })); await tick();
  expect(highlighted.textContent).toContain('"updated": true');
});
it("keeps wrapped text aligned and cancels pending scroll work on teardown", async () => {
  const { target, textarea, frames, flushFrames } = await render(true);
  textarea.scrollTop = 75; textarea.scrollLeft = 20;
  textarea.dispatchEvent(new Event("scroll")); await flushFrames();
  expect(target.querySelector<HTMLElement>(".code-editor-content")!.scrollTop).toBe(75);
  expect(target.querySelector<HTMLElement>(".code-editor-content")!.scrollLeft).toBe(0);
  textarea.dispatchEvent(new Event("scroll")); expect(frames.size).toBe(1);
  await unmount(instances.pop()!); expect(frames.size).toBe(0);
  textarea.dispatchEvent(new Event("scroll")); expect(frames.size).toBe(0);
});

it("supports lowercase/uppercase undo-redo shortcuts, resets history on external value changes, and fires onchange on Tab", async () => {
  const box = new SvelteMap<string, string>([["value", "alpha"]]);
  const onchange = vi.fn();
  const target = document.createElement("div");
  document.body.append(target);
  instances.push(mount(CodeEditor, {
    target,
    props: {
      get value() { return box.get("value") ?? ""; },
      set value(v: string) { box.set("value", v); },
      onchange,
      language: "jsonc",
    },
  }));
  await tick();

  const textarea = target.querySelector("textarea")!;
  textarea.value = "beta";
  textarea.dispatchEvent(new Event("input", { bubbles: true }));
  await tick();

  textarea.value = "gamma";
  textarea.dispatchEvent(new Event("input", { bubbles: true }));
  await tick();
  expect(box.get("value")).toBe("gamma");

  // Lowercase Ctrl+z undoes, uppercase Ctrl+Shift+Z redoes
  textarea.dispatchEvent(new KeyboardEvent("keydown", { key: "z", ctrlKey: true, bubbles: true, cancelable: true }));
  await tick();
  expect(box.get("value")).toBe("beta");

  textarea.dispatchEvent(new KeyboardEvent("keydown", { key: "Z", ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }));
  await tick();
  expect(box.get("value")).toBe("gamma");

  // Lowercase Ctrl+z undoes, uppercase Ctrl+Y redoes
  textarea.dispatchEvent(new KeyboardEvent("keydown", { key: "z", ctrlKey: true, bubbles: true, cancelable: true }));
  await tick();
  expect(box.get("value")).toBe("beta");

  textarea.dispatchEvent(new KeyboardEvent("keydown", { key: "Y", ctrlKey: true, bubbles: true, cancelable: true }));
  await tick();
  expect(box.get("value")).toBe("gamma");

  // External value change resets undo stack so Ctrl+Z cannot revert to previous document
  box.set("value", "external-doc");
  await tick();
  textarea.dispatchEvent(new KeyboardEvent("keydown", { key: "z", ctrlKey: true, bubbles: true, cancelable: true }));
  await tick();
  expect(box.get("value")).toBe("external-doc");

  // Tab inserts indentation and invokes onchange
  onchange.mockClear();
  textarea.selectionStart = 0;
  textarea.selectionEnd = 0;
  textarea.dispatchEvent(new KeyboardEvent("keydown", { key: "Tab", bubbles: true, cancelable: true }));
  await tick();
  expect(box.get("value")).toBe("  external-doc");
  expect(onchange).toHaveBeenCalledOnce();
});
