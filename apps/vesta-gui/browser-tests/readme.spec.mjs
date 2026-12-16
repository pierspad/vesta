import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { expect, test } from "./browser-fixture.mjs";

test.skip(process.env.VESTA_README !== "1", "Explicit documentation generation only");
test.use({ viewport: { width: 1440, height: 960 }, deviceScaleFactor: 1 });
test("capture the README gallery with local demo files", async ({page}, info) => {
  const out = fileURLToPath(new URL("../../../docs/screenshots/", import.meta.url));
  mkdirSync(out, { recursive: true });
  const button = name => page.getByRole("button", { name, exact: true }).first();
  const capture = async name => {
    await page.mouse.move(0, 0);
    await page.evaluate(() => document.fonts.ready);
    await expect(page.getByRole("tooltip")).toBeHidden();
    const png = info.outputPath(name + ".png");
    await page.screenshot({path: png, animations: "disabled", caret: "hide"});
    execFileSync("cwebp", ["-quiet", "-q", "88", "-sharp_yuv", png, "-o", out + name + ".webp"]);
  };
  await page.goto("/browser-tests/harness.html");
  await button("Upload media").click();
  await expect(page.getByRole("cell", { name: "Episode01.mp4", exact: true })).toBeVisible();
  await button("No folder selected").click();
  await expect(button("/exports")).toBeVisible();
  await expect(button("Play")).toBeEnabled();
  await capture("flashcards");
  await button("Extract subtitles").click();
  await page.evaluate(() => window.browserFixture.selectFile("/fixtures/movie.mkv"));
  await button("Browse").click();
  await expect(page.getByRole("group", { name: "English" })).toContainText("hdmv_pgs_subtitle");
  await capture("extract");
  await button("Annotate").click();
  await page.evaluate(() => window.browserFixture.selectFile("/fixtures/deck.tsv"));
  await button("Browse flashcard file").click();
  await expect(page.locator("#card-notes")).toBeVisible();
  await capture("annotate");
});
