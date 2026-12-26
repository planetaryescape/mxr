import { expect, test } from "vitest";

import { clearToken, setToken } from "@/lib/tokenStorage";

import { findSettings, SETTINGS } from "./settingsIndex";
import { SECTION_GROUPS } from "./settingsSections";

const SECTIONS = SECTION_GROUPS.flat();
const first = (query: string) => findSettings(query, SECTIONS)[0];

test.each([
  ["dark mode", "Theme"],
  ["density", "Row height"],
  ["font size", "Text size"],
  ["undo send", "Time to undo a send"],
  ["chime", "Play a soft sound when I finish something"],
  ["tracking pixels", "Always load images from"],
  ["bridge token", "Access key"],
  ["hotkeys", "Single-key shortcuts"],
])("%s finds %s", (query, label) => {
  expect(findSettings(query, SECTIONS).map((match) => match.label)).toContain(label);
});

test("a setting's own name comes before settings that only mention it", () => {
  expect(first("volume")?.label).toBe("Volume");
  expect(first("theme")?.label).toBe("Theme");
});

test("a setting that only the Mac app has is found only there", () => {
  const labels = () => findSettings("global hotkey", SECTIONS).map((match) => match.label);
  expect(labels()).not.toContain("New message from any app");
  window.mxrDesktop = {
    platform: "macos",
    version: "1",
    getShortcut: async () => null,
    setShortcut: async () => null,
    refreshBadge: () => undefined,
  };
  expect(labels()).toContain("New message from any app");
  delete window.mxrDesktop;
});

test("the devices settings are found only at mxr's web address", () => {
  const labels = () => findSettings("touch id", SECTIONS).map((match) => match.label);
  expect(labels()).not.toContain("Passkeys");
  setToken("browser-session");
  expect(labels()).toContain("Passkeys");
  clearToken();
});

test("finds nothing for an empty query or an unknown word", () => {
  expect(findSettings("  ", SECTIONS)).toEqual([]);
  expect(findSettings("zzzxqv", SECTIONS)).toEqual([]);
});

test("every setting belongs to a section that exists", () => {
  const ids = new Set(SECTIONS.map((section) => section.id));
  expect(SETTINGS.filter((setting) => !ids.has(setting.section))).toEqual([]);
});
