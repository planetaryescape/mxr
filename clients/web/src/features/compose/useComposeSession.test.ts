import { describe, expect, test } from "vitest";

import { saveStatusLabel } from "./useComposeSession";

describe("saveStatusLabel", () => {
  test("typing shows unsaved changes, then a save says when it landed", () => {
    expect(saveStatusLabel({ saving: false, dirty: false, lastSavedAt: null })).toBe("");
    expect(saveStatusLabel({ saving: false, dirty: true, lastSavedAt: null })).toBe(
      "Unsaved changes",
    );
    expect(saveStatusLabel({ saving: true, dirty: true, lastSavedAt: null })).toBe("Saving…");
    expect(saveStatusLabel({ saving: false, dirty: false, lastSavedAt: new Date() })).toBe(
      "Saved just now",
    );
  });

  test("a recovery timestamp never claims canonical persistence", () => {
    expect(
      saveStatusLabel({ saving: false, dirty: false, lastSavedAt: new Date(), recovery: true }),
    ).toBe("Your text is kept");
    expect(saveStatusLabel({ saving: true, dirty: true, lastSavedAt: null, recovery: true })).toBe(
      "Keeping your text…",
    );
    expect(saveStatusLabel({ saving: false, dirty: true, lastSavedAt: null, recovery: true })).toBe(
      "Unsaved changes",
    );
  });
});
