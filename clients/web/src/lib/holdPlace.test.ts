import { expect, test } from "vitest";

import { holdPlace } from "./holdPlace";

const same = (id: string) => id;
const hold = (items: string[], before: string[], ...kept: string[]) =>
  holdPlace(items, before, same, (id) => kept.includes(id));

test("a kept item goes back after the neighbour that was above it", () => {
  expect(hold(["a", "c"], ["a", "b", "c"], "b")).toEqual(["a", "b", "c"]);
});

test("a kept first item stays above the one that was below it when mail arrives", () => {
  expect(hold(["new", "b"], ["a", "b"], "a")).toEqual(["new", "a", "b"]);
});

test("kept neighbours keep their order, also when the list empties", () => {
  expect(hold(["a", "d"], ["a", "b", "c", "d"], "b", "c")).toEqual(["a", "b", "c", "d"]);
  expect(hold([], ["a", "b"], "a", "b")).toEqual(["a", "b"]);
});

test("the list itself comes back when nothing is missing or kept", () => {
  const items = ["a"];
  expect(holdPlace(items, ["a", "b"], same, () => false)).toBe(items);
});
