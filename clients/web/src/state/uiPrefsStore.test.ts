/* @vitest-environment jsdom */

import { describe, expect, test } from "vitest";

import {
  DEFAULT_READING_DISPLAY,
  readReadingDisplay,
  migrateUiPrefs,
  useUiPrefs,
} from "./uiPrefsStore";

describe("compose editor preference", () => {
  test("a saved Rich text choice is kept, not migrated to the new default", async () => {
    await useUiPrefs.persist
      .getOptions()
      .storage?.setItem("mxr.uiPrefs", { state: { composeEditor: "tiptap" }, version: 2 });
    await useUiPrefs.persist.rehydrate();
    expect(useUiPrefs.getState().composeEditor).toBe("tiptap");
  });
});

describe("theme preference", () => {
  test("new installs use Auto and saved explicit canvas choices survive migration", () => {
    expect(useUiPrefs.getInitialState().emailHtmlTheme).toBe("auto");
    expect(migrateUiPrefs({ emailHtmlTheme: "dark" }, 4)).toEqual({
      emailHtmlTheme: "dark",
      contrast: "system",
    });
    expect(migrateUiPrefs({ emailHtmlTheme: "original" }, 4)).toEqual({
      emailHtmlTheme: "original",
      contrast: "system",
    });
    expect(migrateUiPrefs({ emailHtmlTheme: "unexpected" }, 4)).toEqual({
      contrast: "system",
    });
  });
});

describe("notification preference", () => {
  test("starts with people and to-dos, and keeps all new mail or a VIP list already chosen", () => {
    expect(useUiPrefs.getInitialState().notifyAbout).toBe("people-and-todos");
    expect(migrateUiPrefs({ notificationsEnabled: true, notifyAllNewMail: true }, 7)).toEqual({
      notificationsEnabled: true,
      notifyAbout: "everything",
    });
    expect(migrateUiPrefs({ vipAllowlist: ["@acme.com"] }, 7)).toMatchObject({
      notifyAbout: "vips",
    });
    expect(
      migrateUiPrefs({ notificationsEnabled: true, notifyAllNewMail: false, vipAllowlist: [] }, 7),
    ).toEqual({ notificationsEnabled: true, vipAllowlist: [] });
  });
});

describe("reading display preference", () => {
  test("repairs stored values field by field", () => {
    expect(readReadingDisplay(null)).toEqual(DEFAULT_READING_DISPLAY);
    expect(readReadingDisplay([])).toEqual(DEFAULT_READING_DISPLAY);
    expect(
      readReadingDisplay({
        theme: "sepia",
        typeface: "removed",
        size: 999,
        spacing: "airy",
        pen: "x",
      }),
    ).toEqual({ theme: "sepia", typeface: "serif", size: 20, spacing: "airy" });
  });
});
