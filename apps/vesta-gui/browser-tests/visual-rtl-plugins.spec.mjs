import { readFileSync } from "node:fs";
import { expect, test } from "./browser-fixture.mjs";

const ALL_26_WIDGET_TYPES = [
  "column",
  "row",
  "card",
  "text",
  "heading",
  "textInput",
  "textArea",
  "passwordInput",
  "numberInput",
  "select",
  "checkbox",
  "button",
  "list",
  "table",
  "image",
  "mediaPlayer",
  "pagination",
  "progress",
  "fileOutput",
  "divider",
  "settings",
  "link",
  "externalLink",
  "segmented",
  "pathInput",
  "languageSelect",
];

function buildAll26WidgetsMainScreen() {
  return {
    root: {
      type: "column",
      id: "showcase_root",
      gap: 12,
      children: [
        {
          type: "button",
          id: "header_action",
          label: "Header Action",
          variant: "secondary",
          placement: "header",
        },
        {
          type: "heading",
          id: "main_heading",
          text: "26-Widget Showcase Workspace",
          level: 2,
        },
        {
          type: "text",
          id: "intro_text",
          text: "Verifying all declarative widget types in PluginRenderer.",
          variant: "normal",
        },
        {
          type: "card",
          id: "showcase_card",
          title: "Interactive Controls",
          subtitle: "Inputs, selectors, and triggers",
          accent: "indigo",
          children: [
            {
              type: "row",
              id: "actions_row",
              gap: 8,
              align: "between",
              children: [
                {
                  type: "button",
                  id: "open_detail",
                  label: "Open Detail",
                  variant: "primary",
                },
                {
                  type: "button",
                  id: "accent_btn",
                  label: "Accent Action",
                  variant: "accent",
                },
                {
                  type: "button",
                  id: "success_btn",
                  label: "Success Action",
                  variant: "success",
                },
                {
                  type: "button",
                  id: "danger_btn",
                  label: "Danger Action",
                  variant: "danger",
                },
              ],
            },
            {
              type: "textInput",
              id: "query_input",
              label: "Search query",
              placeholder: "Type query...",
              defaultValue: "Spirited Away",
            },
            {
              type: "textArea",
              id: "notes_area",
              label: "Notes",
              placeholder: "Add notes...",
              defaultValue: "Sample multiline note",
              rows: 2,
            },
            {
              type: "passwordInput",
              id: "api_secret",
              label: "API Secret",
              placeholder: "Enter secret...",
              defaultValue: "top-secret-token",
            },
            {
              type: "numberInput",
              id: "limit_num",
              label: "Result limit",
              min: 1,
              max: 50,
              step: 1,
              defaultValue: 10,
            },
            {
              type: "select",
              id: "format_select",
              label: "Subtitle format",
              options: [
                { label: "SRT", value: "srt" },
                { label: "ASS", value: "ass" },
              ],
              defaultValue: "srt",
            },
            {
              type: "languageSelect",
              id: "lang_select",
              label: "Target language",
              scope: "core",
              defaultValue: "ja",
            },
            {
              type: "segmented",
              id: "mode_segmented",
              label: "View mode",
              options: [
                { value: "compact", label: "Compact" },
                { value: "full", label: "Full", badge: "New" },
              ],
              defaultValue: "compact",
            },
            {
              type: "checkbox",
              id: "auto_fetch_cb",
              label: "Auto-fetch metadata",
              defaultValue: true,
            },
            {
              type: "pathInput",
              id: "media_path",
              label: "Media file",
              pickerType: "file",
              defaultValue: "/fixtures/Episode01.mp4",
            },
          ],
        },
        { type: "divider", id: "mid_divider" },
        {
          type: "list",
          id: "items_list",
          items: [
            {
              id: "ep-1",
              title: "Episode 01",
              subtitle: "Matched subtitle track",
              badge: "Ready",
              language: "ja",
              meta: ["1080p", "24m"],
              actions: [
                { id: "open_detail", label: "Inspect", variant: "primary" },
              ],
            },
          ],
        },
        {
          type: "table",
          id: "metrics_table",
          headers: ["Track", "Language", "Lines"],
          rows: [
            ["01", "Japanese", 412],
            ["02", "Arabic", 408],
          ],
        },
        {
          type: "image",
          id: "cover_img",
          src: "https://example.invalid/poster.png",
          alt: "Poster preview",
          aspect: "wide",
        },
        {
          type: "mediaPlayer",
          id: "preview_player",
          kind: "audio",
          src: "",
          title: "Audio Clip Preview",
          caption: "Safe fallback when clip is unattached",
        },
        {
          type: "pagination",
          id: "results_pager",
          page: 2,
          totalPages: 5,
          totalItems: 42,
        },
        {
          type: "progress",
          id: "sync_progress",
          value: 65,
          max: 100,
          label: "Indexing library",
        },
        {
          type: "fileOutput",
          id: "generated_file",
          path: "/exports/showcase.srt",
          label: "Exported Subtitle",
        },
        {
          type: "row",
          id: "links_row",
          gap: 12,
          children: [
            {
              type: "link",
              id: "repo_link",
              label: "Vesta Repository",
              url: "https://github.com/vesta-learning/vesta",
            },
            {
              type: "externalLink",
              id: "docs_link",
              label: "Plugin Guide",
              url: "https://pierspad.com",
            },
          ],
        },
        {
          type: "settings",
          id: "inline_settings",
          fields: [
            {
              id: "apiEndpoint",
              label: "Plugin Endpoint",
              type: "text",
              defaultValue: "https://example.invalid",
            },
            {
              id: "pluginSecret",
              label: "Plugin Secret",
              type: "password",
              defaultValue: "secret",
            },
            {
              id: "autoSync",
              label: "Auto Sync",
              type: "checkbox",
              defaultValue: true,
            },
          ],
        },
      ],
    },
    footer: {
      left: [{ type: "text", id: "footer_left_txt", text: "26 widgets active", size: "sm" }],
      center: [{ type: "button", id: "footer_center_btn", label: "Refresh View", variant: "secondary" }],
      right: [{ type: "button", id: "footer_flashcards_btn", label: "Send to Flashcards", variant: "flashcards" }],
    },
  };
}

function buildDetailScreen() {
  return {
    screen: "detail",
    root: {
      type: "column",
      id: "detail_root",
      gap: 12,
      children: [
        { type: "heading", id: "detail_heading", text: "Detail Screen", level: 2 },
        { type: "text", id: "detail_body", text: "Navigated to detail view inside plugin history stack." },
      ],
    },
    footer: {
      left: [{ type: "text", id: "detail_footer_txt", text: "Detail screen active", size: "sm" }],
      right: [{ type: "button", id: "detail_handoff_btn", label: "Open in Flashcards", variant: "flashcards" }],
    },
  };
}

async function installAndOpenShowcasePlugin(page, pluginsLabel = "Plugins") {
  const mainScreen = buildAll26WidgetsMainScreen();
  const detailScreen = buildDetailScreen();

  // Sanity-check that the fixture tree covers every single WidgetType
  const seenTypes = new Set();
  const walk = (node) => {
    if (!node || typeof node !== "object") return;
    if (node.type) seenTypes.add(node.type);
    if (Array.isArray(node.children)) node.children.forEach(walk);
  };
  walk(mainScreen.root);
  for (const slot of ["left", "center", "right"]) {
    (mainScreen.footer[slot] ?? []).forEach(walk);
  }
  expect([...seenTypes].sort()).toEqual([...ALL_26_WIDGET_TYPES].sort());

  await page.evaluate(({ mainScreen, detailScreen }) => {
    window.browserFixture.setPluginScreens({
      main: mainScreen,
      detail: detailScreen,
    });
    window.browserFixture.setPluginDispatchHandler((args) => {
      const widgetId = args?.event?.widgetId;
      if (widgetId === "open_detail") {
        return detailScreen;
      }
      if (widgetId === "footer_flashcards_btn" || widgetId === "detail_handoff_btn") {
        window.browserFixture.emitPluginFlashcards({
          videoPath: "/fixtures/PluginVideo.mp4",
          subtitlePath: "/fixtures/PluginSubs.ja.srt",
          subtitleLanguage: "ja",
        });
      }
      const screen = args?.event?.screen || "main";
      return screen === "detail" ? detailScreen : mainScreen;
    });
  }, { mainScreen, detailScreen });

  const nav = page.getByRole("navigation");
  await nav.getByRole("button", { name: pluginsLabel, exact: true }).click();
  const repoInput = page.getByPlaceholder("https://github.com/owner/repository");
  await expect(repoInput).toBeVisible();
  await repoInput.fill("https://github.com/vesta/demo-plugin");
  await page.locator("main button:visible").filter({ hasText: /Install Plugin|تثبيت الإضافة/ }).click();

  const installDialog = page.getByRole("dialog");
  await expect(installDialog).toBeVisible();
  await installDialog.getByRole("button", { name: /Confirm & Install|تأكيد وتثبيت/ }).click();
  await expect(installDialog).toBeHidden();

  await page.getByRole("button", { name: /^(Open|فتح)$/ }).first().click();
  await expect(page.getByRole("heading", { name: "26-Widget Showcase Workspace", exact: true })).toBeVisible();
}

test("Plugin 26-widget showcase renders all widgets, preserves multi-screen history stack, and hands off to Flashcards", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto("/browser-tests/harness.html?language=en");

  await installAndOpenShowcasePlugin(page);

  // Verify header, body, and footer slots rendered across all 26 widget types
  await expect(page.getByRole("button", { name: "Header Action", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Refresh View", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Send to Flashcards", exact: true })).toBeVisible();
  await expect(page.getByRole("table")).toBeVisible();
  await expect(page.getByRole("progressbar", { name: "Indexing library" })).toBeVisible();
  await expect(page.getByText("/exports/showcase.srt", { exact: true })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Plugin Settings", exact: true })).toBeVisible();
  await expect(page.getByRole("link", { name: "Vesta Repository", exact: true })).toBeVisible();
  await expect(page.getByRole("link", { name: "Plugin Guide", exact: true })).toBeVisible();
  await expect(page.locator("[data-plugin-pagination='results_pager']")).toBeVisible();

  // Navigate main -> detail -> Back (returns to main) -> Back (exits to Plugins list)
  await page.getByRole("button", { name: "Open Detail", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Detail Screen", exact: true })).toBeVisible();

  await page.getByRole("button", { name: "Back", exact: true }).click();
  await expect(page.getByRole("heading", { name: "26-Widget Showcase Workspace", exact: true })).toBeVisible();

  await page.getByRole("button", { name: "Back", exact: true }).click();
  await expect(page.getByRole("heading", { name: /Installed Plugins/ })).toBeVisible();

  // Re-open plugin and exercise plugin:openInFlashcards handoff
  await page.getByRole("button", { name: "Open", exact: true }).click();
  await expect(page.getByRole("heading", { name: "26-Widget Showcase Workspace", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Send to Flashcards", exact: true }).click();

  const confirmDialog = page.getByRole("dialog");
  if (await confirmDialog.isVisible().catch(() => false)) {
    await confirmDialog.getByRole("button").last().click();
  }

  await expect(page.getByRole("cell", { name: "PluginSubs.ja.srt", exact: true })).toBeVisible();
  await expect(page.getByRole("cell", { name: "PluginVideo.mp4", exact: true })).toBeVisible();
});

async function assertNoContainerHorizontalOverflow(page, contextLabel) {
  const issues = await page.evaluate(() => {
    const problems = [];
    const docOverflow = document.documentElement.scrollWidth - document.documentElement.clientWidth;
    if (docOverflow > 1) {
      problems.push(`documentElement overflow=${docOverflow}`);
    }
    const selectors = ["main", ".plugin-renderer", ".settings-scroll", "dialog"];
    for (const sel of selectors) {
      for (const el of document.querySelectorAll(sel)) {
        const rect = el.getBoundingClientRect();
        if (rect.width <= 0 || rect.height <= 0) continue;
        const style = getComputedStyle(el);
        if (style.display === "none" || style.visibility === "hidden") continue;
        const delta = el.scrollWidth - el.clientWidth;
        if (delta > 1) {
          problems.push(`${sel} overflow=${delta} (scrollWidth=${el.scrollWidth}, clientWidth=${el.clientWidth})`);
        }
      }
    }
    for (const band of document.querySelectorAll("[data-footer-actions]")) {
      const bRect = band.getBoundingClientRect();
      if (bRect.width <= 0 || bRect.height <= 0) continue;
      for (const child of band.querySelectorAll("button, [role='tab'], [role='tablist']")) {
        const cRect = child.getBoundingClientRect();
        if (cRect.width <= 0 || cRect.height <= 0) continue;
        if (cRect.left < bRect.left - 1 || cRect.right > bRect.right + 1) {
          problems.push(`[data-footer-actions] child '${child.textContent?.trim()}' outside bounds (${cRect.left}..${cRect.right} vs ${bRect.left}..${bRect.right})`);
        }
      }
    }
    return problems;
  });
  expect(issues, `Horizontal overflow in ${contextLabel}`).toEqual([]);
}

async function assertSegmentedPillBounds(containerLocator, activeBtnLocator, label) {
  const metrics = await containerLocator.evaluate((container, activeSelector) => {
    const pill = container.querySelector(":scope > span, :scope > .export-format-pill");
    const activeBtn = container.querySelector(activeSelector);
    if (!pill || !activeBtn) return { missing: true };
    const cRect = container.getBoundingClientRect();
    const pRect = pill.getBoundingClientRect();
    const bRect = activeBtn.getBoundingClientRect();
    return {
      missing: false,
      containerLeft: cRect.left,
      containerRight: cRect.right,
      pillLeft: pRect.left,
      pillRight: pRect.right,
      pillMid: (pRect.left + pRect.right) / 2,
      btnLeft: bRect.left,
      btnRight: bRect.right,
      btnMid: (bRect.left + bRect.right) / 2,
    };
  }, activeBtnLocator);

  expect(metrics.missing, `${label}: missing pill or active button`).toBe(false);
  expect(metrics.pillLeft, `${label}: pill left inside track`).toBeGreaterThanOrEqual(metrics.containerLeft - 1);
  expect(metrics.pillRight, `${label}: pill right inside track`).toBeLessThanOrEqual(metrics.containerRight + 1);
  expect(Math.abs(metrics.pillMid - metrics.btnMid), `${label}: pill aligns with active button`).toBeLessThanOrEqual(6);
}

for (const { width, height } of [
  { width: 460, height: 520 },
  { width: 1280, height: 800 },
]) {
  test(`Arabic RTL layout, inner scroll containers, segmented pills, and switch knobs fit cleanly at ${width}x${height}`, async ({ page }) => {
    const ar = JSON.parse(readFileSync(new URL("../src/lib/i18n/locales/ar.json", import.meta.url), "utf8"));
    await page.setViewportSize({ width, height });
    await page.goto("/browser-tests/harness.html?language=ar");
    await expect(page.locator("html")).toHaveAttribute("dir", "rtl");
    await expect(page.locator("html")).toHaveAttribute("lang", "ar");

    const nav = page.getByRole("navigation");

    // All primary workflow tabs
    for (const tabKey of ["flashcards", "extract", "translate", "transcribe", "sync", "revision", "refine"]) {
      await nav.getByRole("button", { name: ar[`nav.${tabKey}`], exact: true }).click();
      await expect(page.locator("[data-footer-actions]:visible")).toBeVisible();
      await assertNoContainerHorizontalOverflow(page, `${tabKey} @ ${width}x${height}`);
    }

    // ExtractFooterBar segmented pill in RTL (both embedded & hardcoded)
    await nav.getByRole("button", { name: ar["nav.extract"], exact: true }).click();
    const extractTablist = page.getByRole("tablist", { name: ar["nav.extract"] });
    await expect(extractTablist).toBeVisible();
    await assertSegmentedPillBounds(extractTablist, '[role="tab"][aria-selected="true"]', `ExtractFooterBar embedded @ ${width}x${height}`);
    await extractTablist.getByRole("tab", { name: ar["extract.modeHardcoded"], exact: true }).click();
    await page.waitForTimeout(240);
    await assertSegmentedPillBounds(extractTablist, '[role="tab"][aria-selected="true"]', `ExtractFooterBar hardcoded @ ${width}x${height}`);

    // Notifications dialog in RTL
    await page.locator("aside").getByRole("button", { name: ar["notifications.title"], exact: true }).click();
    const notifDialog = page.getByRole("dialog", { name: ar["notifications.title"] });
    await expect(notifDialog).toBeVisible();
    await assertNoContainerHorizontalOverflow(page, `notifications dialog @ ${width}x${height}`);
    await notifDialog.getByRole("button", { name: ar["common.close"], exact: true }).click();
    await expect(notifDialog).toBeHidden();

    // Settings -> Overview + STT
    await page.locator("aside").getByRole("button", { name: ar["nav.settings"], exact: true }).first().click();
    await expect(page.locator(".settings-scroll")).toBeVisible();
    await assertNoContainerHorizontalOverflow(page, `settings overview @ ${width}x${height}`);

    // ToggleRow knob bounds in RTL (updates check on startup)
    const updateSwitch = page.getByRole("switch", { name: ar["settings.updatesCheckOnStartup"], exact: true });
    await updateSwitch.scrollIntoViewIfNeeded();
    const checkSwitchBounds = async (stateLabel) => {
      const box = await updateSwitch.evaluate((btn) => {
        const knob = btn.querySelector("div");
        if (!knob) return null;
        const sRect = btn.getBoundingClientRect();
        const kRect = knob.getBoundingClientRect();
        return { sLeft: sRect.left, sRight: sRect.right, kLeft: kRect.left, kRight: kRect.right, kMid: (kRect.left + kRect.right) / 2 };
      });
      expect(box, stateLabel).not.toBeNull();
      expect(box.kLeft, `${stateLabel} left`).toBeGreaterThanOrEqual(box.sLeft - 1);
      expect(box.kRight, `${stateLabel} right`).toBeLessThanOrEqual(box.sRight + 1);
      return box.kMid;
    };
    const midOff = await checkSwitchBounds(`ToggleRow off @ ${width}x${height}`);
    await updateSwitch.click();
    await page.waitForTimeout(240);
    const midOn = await checkSwitchBounds(`ToggleRow on @ ${width}x${height}`);
    expect(midOn, `RTL switch knob moves left when enabled @ ${width}x${height}`).toBeLessThan(midOff);

    // OverviewSettingsPanel 3-option export format pill & ExportFallbackSelector pill in RTL
    await page.locator("aside").getByRole("switch", { name: ar["nav.expertMode"], exact: true }).click();
    await assertNoContainerHorizontalOverflow(page, `settings overview expert @ ${width}x${height}`);
    if (width >= 1000) {
      const formatTrack = page.locator(".export-format-pill").locator("..");
      await formatTrack.scrollIntoViewIfNeeded();
      await assertSegmentedPillBounds(formatTrack, 'button[aria-pressed="true"]', `Overview export pill apkg @ ${width}x${height}`);
      await formatTrack.getByRole("button", { name: new RegExp(ar["flashcards.exportAnkiConnectTitle"]) }).click();
      await page.waitForTimeout(240);
      await assertSegmentedPillBounds(formatTrack, 'button[aria-pressed="true"]', `Overview export pill anki @ ${width}x${height}`);

      const fallbackTrack = page.getByRole("button", { name: /^TSV$/ }).locator("..");
      await fallbackTrack.scrollIntoViewIfNeeded();
      await assertSegmentedPillBounds(fallbackTrack, 'button[aria-pressed="true"]', `ExportFallbackSelector apkg @ ${width}x${height}`);
      await fallbackTrack.getByRole("button", { name: /^TSV$/ }).click();
      await page.waitForTimeout(240);
      await assertSegmentedPillBounds(fallbackTrack, 'button[aria-pressed="true"]', `ExportFallbackSelector tsv @ ${width}x${height}`);
    }

    // Settings -> STT (#whisper-bench-recommendation)
    await nav.getByRole("button", { name: ar["settings.section.whisper"], exact: true }).click();
    await expect(page.locator("#whisper-bench-recommendation")).toBeVisible();
    await assertNoContainerHorizontalOverflow(page, `settings stt @ ${width}x${height}`);

    // Exit Settings -> open 26-widget plugin in Arabic RTL
    await page.locator("aside").getByRole("button", { name: ar["nav.settings"], exact: true }).first().click();
    await installAndOpenShowcasePlugin(page, ar["nav.plugins"]);
    await assertNoContainerHorizontalOverflow(page, `26-widget plugin @ ${width}x${height}`);
  });
}

async function auditContrastOnVisibleControls(page, label, selectors, collector = null) {
  const failures = await page.evaluate(({ selectors }) => {
    const canvas = document.createElement("canvas");
    canvas.width = 1;
    canvas.height = 1;
    const ctx = canvas.getContext("2d", { willReadFrequently: true });

    const parseColor = (cssColor) => {
      if (!cssColor || cssColor === "transparent" || cssColor === "none") {
        return { r: 0, g: 0, b: 0, a: 0 };
      }
      const rgbMatch = cssColor.match(/^rgba?\(\s*([\d.]+)[,\s]+([\d.]+)[,\s]+([\d.]+)(?:\s*[,/]\s*([\d.]+%?))?\s*\)$/i);
      if (rgbMatch) {
        const rawA = rgbMatch[4];
        const a = rawA === undefined ? 1 : rawA.endsWith("%") ? parseFloat(rawA) / 100 : parseFloat(rawA);
        return { r: parseFloat(rgbMatch[1]), g: parseFloat(rgbMatch[2]), b: parseFloat(rgbMatch[3]), a };
      }
      const srgbMatch = cssColor.match(/^color\(srgb\s+([\d.]+)\s+([\d.]+)\s+([\d.]+)(?:\s*\/\s*([\d.]+%?))?\)$/i);
      if (srgbMatch) {
        const rawA = srgbMatch[4];
        const a = rawA === undefined ? 1 : rawA.endsWith("%") ? parseFloat(rawA) / 100 : parseFloat(rawA);
        return {
          r: parseFloat(srgbMatch[1]) * 255,
          g: parseFloat(srgbMatch[2]) * 255,
          b: parseFloat(srgbMatch[3]) * 255,
          a,
        };
      }
      ctx.clearRect(0, 0, 1, 1);
      ctx.fillStyle = "rgba(0, 0, 0, 0)";
      ctx.fillStyle = cssColor;
      ctx.fillRect(0, 0, 1, 1);
      const [r, g, b, a] = ctx.getImageData(0, 0, 1, 1).data;
      return { r, g, b, a: a / 255 };
    };

    const compositeOver = (fg, bg) => ({
      r: fg.r * fg.a + bg.r * (1 - fg.a),
      g: fg.g * fg.a + bg.g * (1 - fg.a),
      b: fg.b * fg.a + bg.b * (1 - fg.a),
      a: 1,
    });

    const linearize = (v) => {
      const s = v / 255;
      return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
    };
    const luminance = (c) => 0.2126 * linearize(c.r) + 0.7152 * linearize(c.g) + 0.0722 * linearize(c.b);
    const contrastRatio = (fg, bg) => {
      const l1 = luminance(fg);
      const l2 = luminance(bg);
      return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
    };

    const rootBg = parseColor(
      getComputedStyle(document.body).backgroundColor !== "rgba(0, 0, 0, 0)"
        ? getComputedStyle(document.body).backgroundColor
        : getComputedStyle(document.documentElement).getPropertyValue("--bg").trim() || "#030712",
    );
    const opaqueRootBg = rootBg.a >= 0.99 ? rootBg : { r: 3, g: 7, b: 18, a: 1 };

    const effectiveBackground = (el) => {
      const chain = [];
      let cur = el;
      while (cur && cur.nodeType === 1) {
        const bg = parseColor(getComputedStyle(cur).backgroundColor);
        if (bg.a > 0) chain.push(bg);
        if (bg.a >= 0.99) break;
        cur = cur.parentElement;
      }
      let acc = opaqueRootBg;
      for (let i = chain.length - 1; i >= 0; i--) {
        acc = compositeOver(chain[i], acc);
      }
      return acc;
    };

    const hasDirectText = (el) =>
      Array.from(el.childNodes).some((n) => n.nodeType === 3 && n.textContent.trim().length > 0);

    const issues = [];
    const seen = new Set();
    for (const sel of selectors) {
      for (const el of document.querySelectorAll(sel)) {
        if (seen.has(el)) continue;
        seen.add(el);
        const rect = el.getBoundingClientRect();
        if (rect.width <= 0 || rect.height <= 0) continue;
        if (el.closest("[aria-hidden='true'], .sr-only, [disabled], [aria-disabled='true']")) continue;
        const style = getComputedStyle(el);
        if (style.display === "none" || style.visibility === "hidden" || parseFloat(style.opacity) < 0.9) continue;
        if (style.webkitTextFillColor === "rgba(0, 0, 0, 0)" || style.backgroundClip === "text") continue;
        if (!hasDirectText(el) && el.children.length > 0) continue;
        const text = el.textContent?.trim();
        if (!text || /^[\s•·.…]+$/.test(text)) continue;

        const fg = parseColor(style.color);
        if (fg.a === 0) continue;
        const bg = effectiveBackground(el);
        const compositedFg = fg.a < 1 ? compositeOver(fg, bg) : fg;
        const ratio = contrastRatio(compositedFg, bg);

        const fontSize = parseFloat(style.fontSize) || 14;
        const fontWeight = parseInt(style.fontWeight, 10) || 400;
        const isLarge = fontSize >= 24 || (fontSize >= 18.67 && fontWeight >= 700);
        const required = isLarge ? 3.0 : 4.5;

        if (ratio < required) {
          issues.push({
            text: text.slice(0, 40),
            tag: el.tagName.toLowerCase(),
            ratio: Number(ratio.toFixed(2)),
            required,
            color: style.color,
            bg: `rgb(${Math.round(bg.r)}, ${Math.round(bg.g)}, ${Math.round(bg.b)})`,
          });
        }
      }
    }
    return { issues, rootBgLuminance: Number(luminance(opaqueRootBg).toFixed(4)) };
  }, { selectors });

  expect(failures.rootBgLuminance, `${label}: dark surface root luminance`).toBeLessThan(0.08);
  if (collector) {
    for (const issue of failures.issues) collector.push({ label, ...issue });
    return;
  }
  expect(failures.issues, `${label}: WCAG 2.1 contrast violations`).toEqual([]);
}

test("Computed WCAG 2.1 contrast passes across core tabs, Whisper recommendation, 26-widget plugin, and light prefers-color-scheme", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto("/browser-tests/harness.html?language=en");
  const allViolations = [];

  const coreSelectors = [
    "main h1",
    "main h2",
    "main h3",
    "main label",
    "main p:not([class*='text-gray-500'])",
    "main .btn-primary",
    "main .btn-secondary",
    "main [data-footer-actions] button",
    "main [data-footer-actions] span:not([class*='text-gray-500'])",
  ];

  // Core tabs contrast check
  const nav = page.getByRole("navigation");
  for (const tabLabel of ["Flashcards", "Synchronize", "Revise", "Annotate", "Translate", "Transcribe", "Extract subtitles"]) {
    await nav.getByRole("button", { name: tabLabel, exact: true }).click();
    await expect(page.locator("[data-footer-actions]:visible")).toBeVisible();
    await auditContrastOnVisibleControls(page, `tab:${tabLabel}`, coreSelectors, allViolations);
  }

  // Settings -> STT (#whisper-bench-recommendation) contrast check
  await page.locator("aside").getByRole("button", { name: "Settings", exact: true }).first().click();
  await nav.getByRole("button", { name: "STT", exact: true }).click();
  await expect(page.locator("#whisper-bench-recommendation")).toBeVisible();
  await auditContrastOnVisibleControls(page, "whisper-bench-recommendation", [
    "#whisper-bench-recommendation h3",
    "#whisper-bench-recommendation p",
    "#whisper-bench-recommendation span",
    "#whisper-bench-recommendation button",
  ], allViolations);

  // PluginRenderer buttons, text, badges, settings contrast check
  await page.locator("aside").getByRole("button", { name: "Settings", exact: true }).first().click();
  await installAndOpenShowcasePlugin(page);
  await auditContrastOnVisibleControls(page, "plugin-renderer", [
    ".plugin-renderer p",
    ".plugin-renderer h1",
    ".plugin-renderer h2",
    ".plugin-renderer h3",
    ".plugin-renderer label",
    ".plugin-renderer span",
    ".plugin-renderer button",
    ".plugin-renderer button span",
    ".plugin-renderer td",
    ".plugin-renderer th",
    ".plugin-renderer a",
    "[data-footer-actions] button",
    "[data-footer-actions] span",
  ], allViolations);

  // Emulate light OS colorScheme -> verify app retains dark surfaces & passes contrast
  await page.emulateMedia({ colorScheme: "light" });
  await auditContrastOnVisibleControls(page, "plugin-renderer light-scheme", [
    ".plugin-renderer p",
    ".plugin-renderer h2",
    ".plugin-renderer h3",
    ".plugin-renderer button",
    ".plugin-renderer button span",
  ], allViolations);

  expect(allViolations, "WCAG 2.1 contrast violations").toEqual([]);
});
