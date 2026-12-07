// @vitest-environment happy-dom
import { beforeEach, describe, expect, it, vi } from "vitest";
import { pulseMissingPassword } from "./pluginRuntime";

describe("pulseMissingPassword", () => {
  beforeEach(() => {
    window.matchMedia = vi.fn().mockReturnValue({
      matches: false,
      media: "(prefers-reduced-motion: reduce)",
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    });
  });

  it("pulses on mount when warning is present and on reactive falsy-to-truthy updates", () => {
    const el = document.createElement("input");
    const animate = vi.fn().mockReturnValue({ cancel: vi.fn() });
    el.animate = animate;
    el.getAnimations = vi.fn().mockReturnValue([]);

    // Initially no warning -> no pulse
    const action = pulseMissingPassword(el, undefined);
    expect(animate).not.toHaveBeenCalled();

    // Toggling warning from undefined -> string triggers pulse
    action.update("Required");
    expect(animate).toHaveBeenCalledTimes(1);

    // Updating while already truthy does not re-trigger pulse
    action.update("Still required");
    expect(animate).toHaveBeenCalledTimes(1);

    // Clearing then re-applying triggers pulse again
    action.update(undefined);
    action.update("Required again");
    expect(animate).toHaveBeenCalledTimes(2);
  });

  it("pulses immediately on mount if warning is initially truthy", () => {
    const el = document.createElement("input");
    const animate = vi.fn().mockReturnValue({ cancel: vi.fn() });
    el.animate = animate;
    el.getAnimations = vi.fn().mockReturnValue([]);

    pulseMissingPassword(el, "API key missing");
    expect(animate).toHaveBeenCalledTimes(1);
  });
});
