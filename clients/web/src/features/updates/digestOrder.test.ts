import { expect, test } from "vitest";

import type { UpdateLine, UpdatesDigest } from "./api";
import { keepDigestOrder } from "./digestOrder";

const digest = (at: string, ...ids: string[]) =>
  ({
    cut: { at },
    needs_a_look: ids.map((id) => ({ id }) as UpdateLine),
    changed: [],
    routine: [],
  }) as unknown as UpdatesDigest;

const order = (value: UpdatesDigest) => value.needs_a_look.map((line) => line.id).join("");

test("a line keeps its place in one digest, a new line takes its own, and a new digest starts again", () => {
  const before = digest("08:00", "a", "b", "c", "d");
  expect(order(keepDigestOrder(before, digest("08:00", "a", "c", "d", "b")))).toBe("abcd");
  expect(order(keepDigestOrder(before, digest("08:00", "n", "a", "d", "b")))).toBe("nabd");
  expect(order(keepDigestOrder(before, digest("16:30", "a", "c", "d", "b")))).toBe("acdb");
});
