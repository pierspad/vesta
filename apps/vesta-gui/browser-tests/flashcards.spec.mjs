import { expect, test } from "./browser-fixture.mjs";

const callsFor = (page, command) => page.evaluate(
  (name) => window.browserFixture.calls.filter((call) => call.command === name),
  command,
);

const config = {
  target_subs_path: "/fixtures/Episode01.ja.srt",
  video_path: "/fixtures/Episode01.mp4",
  output_dir: "/exports",
  export_format: "apkg",
};

const previewButton = (page) => page.getByRole("button", { name: "Preview Cards", exact: true });
const generateButton = (page) => page.getByRole("button", { name: "Generate Flashcards", exact: true });
const outputAction = (page) => page.getByRole("button", { name: "Open with default application: /exports/Episode01.apkg" });

test.beforeEach(async ({ page }) => {
  await page.goto("/browser-tests/harness.html");
  await expect(page.getByText("Duplicate sentences", {exact: true})).toBeVisible();
  await expect(page.getByText("Duplicate sentences", {exact: true}).locator("..")).toHaveAttribute("inert", "");
  await page.getByRole("button", { name: "Upload media" }).click();
  await expect(page.getByRole("cell", { name: "Episode01.ja.srt", exact: true })).toBeVisible();
  await expect(page.getByRole("cell", { name: "Episode01.mp4", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "No folder selected", exact: true }).click();
  await expect(page.getByRole("button", { name: "/exports", exact: true })).toBeVisible();
});

test("previews selected files and exports flashcards", async ({ page }, testInfo) => {
  await page.getByRole("switch", { name: "Skip repeated sentences in this episode" }).click();
  await page.getByRole("switch", { name: "Skip sentences already in Anki" }).click();
  await previewButton(page).click();
  const dialog = page.getByRole("dialog", { name: "Preview Cards" });
  await expect(dialog).toBeFocused();
  await expect(page.getByRole("tooltip")).toBeHidden();
  await expect(dialog.getByText("Synthetic subtitle for the browser test", { exact: true })).toBeVisible();
  expect(await callsFor(page, "flashcard_preview")).toMatchObject([{ args: { config } }]);
  await page.mouse.move(0, 0);
  await page.screenshot({ path: testInfo.outputPath("preview.png"), animations: "disabled" });
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(previewButton(page)).toBeFocused();

  await generateButton(page).click();
  await expect.poll(() => callsFor(page, "flashcard_generate")).toMatchObject([{
    args: { config: { ...config, target_subs_path: "/fixtures/preview-target.srt" } },
  }]);
  expect(await callsFor(page, "ankiconnect_sentence_hashes")).toHaveLength(0);
  expect((await callsFor(page, "flashcard_generate"))[0].args.config.filters.exclude_duplicates_subs1).toBe(false);
  expect(await callsFor(page, "save_temp_subtitles")).toMatchObject([{
    args: { useNative: false, lines: [{ subs1_text: "Synthetic subtitle for the browser test" }] },
  }]);
  await page.evaluate(() => window.browserFixture.progress());
  await expect(page.getByText("40%", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Cancel", exact: true })).toBeVisible();

  await page.evaluate(() => window.browserFixture.complete());
  await expect(page.getByText("1 cards generated", { exact: true })).toBeVisible();
  await expect(outputAction(page)).toBeVisible();
  await page.mouse.move(0, 0);
  await page.screenshot({ path: testInfo.outputPath("export.png"), animations: "disabled" });
});

test("shows an unreadable subtitle error and can retry the preview", async ({ page }) => {
  await page.evaluate(() => window.browserFixture.failPreview("Cannot read subtitle fixture"));
  await previewButton(page).click();
  await expect(page.getByRole("alert").filter({ hasText: "Cannot read subtitle fixture" })).toBeVisible();
  await expect(page.getByRole("dialog")).toBeHidden();

  await page.evaluate(() => window.browserFixture.failPreview(null));
  await previewButton(page).click();
  await expect(page.getByRole("dialog").getByText("Synthetic subtitle for the browser test")).toBeVisible();
});

test("cancels a running export without showing a package", async ({ page }) => {
  await generateButton(page).click();
  await expect.poll(() => callsFor(page, "flashcard_generate")).toHaveLength(1);
  await page.getByRole("button", { name: "Cancel", exact: true }).click();

  await expect.poll(() => callsFor(page, "flashcard_cancel")).toHaveLength(1);
  await expect(page.getByText(/Cancelled by user/)).toBeVisible();
  await expect(page.getByRole("button", { name: "New Generation", exact: true })).toBeVisible();
  await expect(outputAction(page)).toHaveCount(0);
});

test("exports bilingual dueling subtitles from preview", async ({ page }) => {
  await page.evaluate(() => window.browserFixture.selectFile(["/fixtures/Episode01.en.srt"]));
  await page.getByRole("button", { name: "Upload media" }).click();
  await expect(page.getByRole("cell", { name: "Episode01.en.srt", exact: true })).toBeVisible();

  await previewButton(page).click();
  const dialog = page.getByRole("dialog", { name: "Preview Cards" });
  await expect(dialog.getByText("Reference subtitle", { exact: true })).toBeVisible();

  await page.evaluate(() => window.browserFixture.selectFile("/exports/Episode01.dueling.ass"));
  await dialog.getByRole("button", { name: "Export Dueling", exact: true }).click();

  await expect.poll(() => callsFor(page, "flashcard_export_dueling")).toMatchObject([{
    args: {
      config: {
        target_subs_path: "/fixtures/Episode01.ja.srt",
        native_subs_path: "/fixtures/Episode01.en.srt",
        filters: { exclude_duplicates_subs1: true, excluded_sentence_hashes: ["sample-hash"] },
      },
      options: {
        format: "ass",
        output_path: "/exports/Episode01.dueling.ass",
        target_first: true,
        include_unmatched: true,
      },
    },
  }]);
  await expect(page.getByText("Exported 1 bilingual lines to Episode01.dueling.ass")).toBeVisible();
});

test("supports per-episode media overrides, unified multi-episode APKG merge, and card filters", async ({ page }) => {
  await page.evaluate(() => window.browserFixture.selectFile(["/fixtures/Episode02.ja.srt", "/fixtures/Episode02.mp4"]));
  await page.getByRole("button", { name: "Upload media" }).click();
  await expect(page.getByRole("cell", { name: "Episode02.ja.srt", exact: true })).toBeVisible();

  const firstRow = page.locator("tbody tr").first();
  await firstRow.getByRole("button", { name: "Settings", exact: true }).click();
  const overrideDialog = page.getByRole("dialog", { name: "Per-movie settings" });
  await expect(overrideDialog).toBeVisible();
  await overrideDialog.getByRole("switch", { name: "Add Audio to Flashcards", exact: true }).click();
  await overrideDialog.getByRole("button", { name: "Save", exact: true }).click();
  await expect(overrideDialog).toBeHidden();
  await expect(firstRow.getByLabel("This movie has custom settings")).toBeVisible();

  await page.getByRole("switch", { name: "Expert Mode" }).click();
  await page.getByRole("button", { name: "Card Filters", exact: true }).click();
  await page.getByRole("button", { name: "Minimum", exact: true }).first().click();
  await page.getByRole("button", { name: "Combine multi-line sentences", exact: true }).click();

  await previewButton(page).click();
  await expect(page.getByRole("dialog", { name: "Preview Cards" })).toBeVisible();
  const modal = page.getByRole("dialog", { name: "Preview Cards" });
  await expect(modal.getByText("Cards 1", { exact: true })).toBeVisible();
  await page.evaluate(() => window.browserFixture.failPreview("Cannot read Episode02"));
  await modal.getByRole("button", { name: "Count all files" }).click();
  await expect(modal.getByRole("alert")).toContainText("Cannot read Episode02");
  await page.evaluate(() => window.browserFixture.failPreview(null));
  await modal.getByRole("button", { name: "Retry" }).click();
  await expect(modal.getByText("Cards 2", { exact: true })).toBeVisible();
  const previewCalls = await callsFor(page, "flashcard_preview");
  expect(previewCalls.at(-1).args.config.target_subs_path).toContain("Episode02");
  expect(previewCalls.at(-1)?.args?.config).toMatchObject({
    filters: { min_chars: 8 },
    combine_sentences: true,
  });
  await page.keyboard.press("Escape");

  await page.getByRole("button", { name: "One APKG total", exact: true }).click();
  await page.evaluate(() => window.browserFixture.setAutoCompleteExport(true));
  await generateButton(page).click();

  await expect.poll(() => callsFor(page, "flashcard_generate")).toHaveLength(2);
  await expect.poll(() => callsFor(page, "flashcard_merge_apkg")).toMatchObject([{
    args: {
      apkgPaths: [
        "/exports/episodes/episode-1/Episode1.apkg",
        "/exports/episodes/episode-2/Episode2.apkg",
      ],
    },
  }]);
});

test("sentence filters recover from offline Anki and reach preview and export", async ({ page }) => {
  await page.evaluate(() => {
    window.browserFixture.ankiOffline = true;
    window.dispatchEvent(new Event("focus"));
  });
  const repeated = page.getByRole("switch", { name: "Skip repeated sentences in this episode" });
  const collection = page.getByRole("switch", { name: "Skip sentences already in Anki" });
  await expect(repeated).toBeChecked();
  await expect(collection).toBeDisabled();
  const retry = page.getByRole("button", { name: "Retry", exact: true });
  await expect(page.getByText(/Collection checks are paused/)).toBeVisible();
  await retry.click();
  await expect(page.getByText(/restart Anki with the right profile/)).toBeVisible();
  await previewButton(page).click();
  await expect(page.getByRole("dialog", { name: "Preview Cards" })).toBeVisible();
  expect((await callsFor(page, "ankiconnect_sentence_hashes"))).toHaveLength(0);
  await page.keyboard.press("Escape");
  await page.evaluate(() => { window.browserFixture.ankiOffline = false; });
  await retry.click();
  await expect(retry).toBeHidden();
  await expect(collection).toBeChecked();
  await previewButton(page).click();
  await expect(page.getByRole("dialog", { name: "Preview Cards" })).toBeVisible();
  const filters = { exclude_duplicates_subs1: true, excluded_sentence_hashes: ["sample-hash"] };
  expect((await callsFor(page, "flashcard_preview")).at(-1).args.config.filters).toMatchObject(filters);
  await page.keyboard.press("Escape");
  await generateButton(page).click();
  await expect.poll(() => callsFor(page, "flashcard_generate")).toMatchObject([{args:{config:{filters}}}]);
});

test("opt-in plugin screens extend Flashcards and Synchronize and pass filter values to exports", async ({ page }) => {
  await page.evaluate(() => sessionStorage.setItem("test-extensions", "1"));
  await page.reload();
  await page.evaluate(() => window.browserFixture.setPluginScreens({
    contains: { root: { type: "textInput", id: "term", label: "Required text", defaultValue: "" } },
    glossary: { root: { type: "text", text: "Check vocabulary first" } },
    speech: { root: { type: "text", text: "Check speech first" } },
    timing: { root: { type: "text", text: "Check timing first" } },
  }));
  await page.getByRole("button", { name: "Upload media" }).click();
  await page.getByRole("button", { name: "No folder selected", exact: true }).click();
  await page.getByRole("switch", { name: "Expert Mode" }).click();
  await page.getByRole("button", { name: "Card Filters", exact: true }).click();
  const toggle = page.getByRole("switch", { name: /Keep matching sentences/ });
  await expect(toggle).not.toBeChecked();
  await toggle.click();
  await page.locator('[data-extension="flashcards.filter"] input').fill("train");
  const filters = [{pluginId:"study-filter", id:"contains", values:{term:"train"}}];
  await previewButton(page).click();
  await expect(page.getByRole("dialog", { name: "Preview Cards" })).toBeVisible();
  expect((await callsFor(page, "flashcard_preview")).at(-1).args.config.plugin_filters).toMatchObject(filters);
  await page.keyboard.press("Escape");
  await generateButton(page).click();
  await expect.poll(() => callsFor(page, "flashcard_generate")).toMatchObject([{args:{config:{plugin_filters:filters}}}]);
  await page.getByRole("button", {name: "Synchronize", exact:true}).click();
  await page.getByRole("switch", {name: /Timing help/}).click();
  await expect(page.getByText("Check timing first")).toBeVisible();
  for (const [tab, title, text] of [
    ["Translate", /Glossary helper/, "Check vocabulary first"],
    ["Transcribe", /Speech helper/, "Check speech first"],
  ]) {
    await page.getByRole("button", { name: tab, exact: true }).click();
    const extension = page.getByRole("switch", { name: title });
    await expect(extension).not.toBeChecked();
    await extension.click();
    await expect(page.getByText(text)).toBeVisible();
  }
});

test("uses MP3 in simple mode and restores the expert codec and bitrate", async ({page}) => {
  const expert = page.getByRole("switch", { name: "Expert Mode" });
  const formats = page.getByRole("group", { name: "Audio format", exact: true });
  await expect(formats).toBeHidden();
  await expert.click();
  await expect(formats.getByRole("button", {name:"MP3"})).toHaveAttribute("aria-pressed", "true");
  const opus = formats.getByRole("button", {name:"Opus"});
  await opus.click();
  await expect(page.getByText(/Opus saves space/)).toHaveCount(0);
  await expert.click();
  await expect(formats).toBeHidden();
  await previewButton(page).click();
  await expect(page.getByRole("dialog", { name: "Preview Cards" })).toBeVisible();
  expect((await callsFor(page, "flashcard_preview")).at(-1).args.config).toMatchObject({audio_format:"mp3",audio_bitrate:128});
  await page.keyboard.press("Escape");
  await expert.click();
  await expect(opus).toHaveAttribute("aria-pressed", "true");
  await generateButton(page).click();
  await expect.poll(() => callsFor(page, "flashcard_generate")).toMatchObject([{args:{config:{audio_format:"opus",audio_bitrate:64}}}]);
});

test("twenty files scroll below an opaque header with the output picker pinned", async ({page}) => {
  await page.setViewportSize({width:1440,height:900});
  const files = Array.from({length:19}, (_, i) => "/fixtures/Episode" + String(i+2).padStart(2,"0") + ".ja.srt");
  await page.evaluate(paths => window.browserFixture.selectFile(paths), files);
  await page.getByRole("button", {name:"Upload media"}).click();
  const region = page.locator(".episode-table-scroll");
  await expect(region.locator("tbody tr")).toHaveCount(20);
  await expect(page.getByRole("switch", {name:"Skip repeated sentences within each file"})).toBeChecked();
  const pinned = page.getByTestId("pinned-files").filter({has:region});
  for (const height of [900, 720]) {
    await page.setViewportSize({width: 1280, height});
    expect(await pinned.evaluate(el => el.scrollHeight - el.clientHeight)).toBeLessThanOrEqual(1);
  }
  await region.evaluate(el => { el.scrollTop = el.scrollHeight; });
  expect(await region.evaluate(el => el.scrollTop)).toBeGreaterThan(0);
  const header = region.locator("thead");
  expect(await header.evaluate(el => getComputedStyle(el).backgroundColor)).toMatch(/^rgb\(/);
  expect(Math.abs((await header.boundingBox()).y - (await region.boundingBox()).y)).toBeLessThan(2);
  await expect(page.getByRole("button", {name:"/exports",exact:true})).toBeInViewport();
});

test("counts the first exclusion per candidate independently of preview search", async ({ page }) => {
  await page.evaluate(() => {
    window.browserFixture.previewRows = ["duplicate", "duplicate", "anki", "min_chars", { plugin: "sample/text" }]
      .map((excluded_by, index) => ({
        index, excluded_by, active: false, subs1_text: "Row " + index,
        start_ms: 0, end_ms: 1000, duration_ms: 1000, leading_context: [], trailing_context: [],
      }));
  });
  await previewButton(page).click();
  const dialog = page.getByRole("dialog", { name: "Preview Cards" });
  await dialog.getByText("Excluded 5").click();
  await dialog.getByRole("textbox").fill("missing");
  await expect(dialog.getByText("Cards 0", { exact: true })).toBeVisible();
  await expect(dialog.locator("dl dd")).toHaveText(["2", "1", "1", "1"]);
  await expect(dialog.locator("dl")).toContainText("sample/text");
  await dialog.getByRole("button", { name: "Review filters" }).click();
  await expect(dialog).toBeHidden();
});
