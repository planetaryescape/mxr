import { expect, test } from "vitest";

import { reregisterCatalog } from "@/lib/actions/catalog";

import { plainProblem } from "./plainProblem";

reregisterCatalog();

test("a key that cannot be used is named without the file's own words", () => {
  const said = "[actions] mail.archive: `F9`: it can't be used. Use one character: `x`";
  expect(plainProblem(said, ["mail.archive"])).toBe("F9: it can't be used. Use one character: x");
  expect(plainProblem(said)).toBe("Archive: F9: it can't be used. Use one character: x");
});

test("a key that starts another shortcut says which one", () => {
  expect(
    plainProblem("mail.archive: web scope `list`: `g` is also the start of `g i`", [
      "mail.archive",
    ]),
  ).toMatch(/^g can't be used, because g.*i starts with it\.$/);
});

test("a key that the browser keeps is shown as the app shows keys", () => {
  const said = "mail.archive: the browser keeps `Mod+w` (close tab), so the web app never sees it";
  expect(plainProblem(said, ["mail.archive"])).toMatch(/^The browser keeps (⌘W|Ctrl\+?W) /i);
});

test("other problems keep their text", () => {
  expect(plainProblem("keys.toml is not valid TOML: line 2")).toBe(
    "keys.toml is not valid TOML: line 2",
  );
});
