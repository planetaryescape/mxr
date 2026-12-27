/* @vitest-environment node */

import { expect, test } from "vitest";

import { litRow } from "./listAdvance";

test("the row under the cursor is lit, else the open email's row", () => {
  expect(litRow(2, 5)).toBe(2);
  expect(litRow(-1, 5)).toBe(5);
});

test("no row is lit when the open email is not in the list", () => {
  expect(litRow(-1, -1)).toBe(-1);
});

test("the first row is lit when no email is open", () => {
  expect(litRow(-1, undefined)).toBe(0);
});
