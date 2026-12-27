import { afterEach, expect, test } from "vitest";

import { caretFor, rememberCaret } from "./lastCaret";

afterEach(() => rememberCaret("", 0));

test("a letter that comes back gets its caret back", () => {
  rememberCaret("Hello Sam, see you.\n", 10);
  expect(caretFor("Hello Sam, see you.")).toBe(10);
});

test("a reopened draft starts at the end of its own text", () => {
  expect(caretFor("Hello")).toBe(5);
  expect(caretFor("Hello Sam,\n\n-- \nAda")).toBe(10);
  expect(caretFor("Hello Sam,\n\n---------- Forwarded message ----------\nHi")).toBe(10);
});

test("a letter that has only a signature starts above it", () => {
  expect(caretFor("\n\n-- \nAda")).toBe(0);
  expect(caretFor("")).toBe(0);
});

test("the caret of one letter does not move into another", () => {
  rememberCaret("Hello Sam,", 5);
  expect(caretFor("Hello Sam, and Maya")).toBe(19);
});
