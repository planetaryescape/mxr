import { afterEach, expect, test } from "vitest";

import { caretFor, rememberCaret } from "./lastCaret";

afterEach(() => rememberCaret(""));

test("a letter that comes back gets its caret back", () => {
  rememberCaret("Hello Sam,");
  expect(caretFor("Hello Sam,\n\nRegards")).toBe(10);
});

test("another letter starts at the top", () => {
  expect(caretFor("Hello")).toBe(0);
  rememberCaret("Hello Sam,");
  expect(caretFor("Dear Ada,")).toBe(0);
});
