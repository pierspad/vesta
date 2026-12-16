import { expect, it } from "vitest";
import { DEFAULT_REFINEMENT_PROMPT, isLegacyDefaultPrompt } from "./refinementPrompt";

it("only upgrades the unmodified previous template", () => {
  const previous = DEFAULT_REFINEMENT_PROMPT.replace(/^5\. User Context:.*$/m,
    '5. User Context: If "User Notes/Context" contains a question or specific request, address it directly and concisely.');
  expect(isLegacyDefaultPrompt(previous)).toBe(true);
  expect(isLegacyDefaultPrompt(previous.replaceAll("\n", "\r\n"))).toBe(true);
  expect(isLegacyDefaultPrompt(DEFAULT_REFINEMENT_PROMPT)).toBe(false);
  expect(isLegacyDefaultPrompt(previous + "\nGive one example.")).toBe(false);
  expect(isLegacyDefaultPrompt(DEFAULT_REFINEMENT_PROMPT.replace("Anki", "custom"))).toBe(false);
});
