/* @vitest-environment node */

import { describe, expect, test } from "vitest";

import { groupByDay, toggleAll } from "./activityRuns";
import type { ActivityEntry } from "./api";
import { describeAction } from "./describeAction";

function entry(id: number, action: string, target: string): ActivityEntry {
  return {
    id,
    ts: Date.UTC(2026, 11, 25, 12, 0, 60 - id),
    action,
    source: "web",
    target_kind: "thread",
    target_id: target,
    tier: "standard",
    redacted: false,
  };
}

describe("activity rows", () => {
  const entries = [
    entry(1, "thread.open", "lease"),
    entry(2, "thread.open", "lease"),
    entry(3, "thread.open", "boiler"),
    entry(4, "mail.archive", "boiler"),
    entry(5, "mail.archive", "boiler"),
    entry(6, "thread.open", "lease"),
  ];

  test("looks at one email in a row become one line, and changes never do", () => {
    const [day] = groupByDay(entries, false);
    expect(day?.runs.map((run) => run.ids)).toEqual([[1, 2], [3], [4], [5], [6]]);
  });

  test("the technical view keeps every entry", () => {
    const [day] = groupByDay(entries, true);
    expect(day?.runs).toHaveLength(6);
  });

  test("ticking a folded line ticks all of it, and unticks all of it", () => {
    const ticked = toggleAll(new Set([1]), [1, 2]);
    expect([...ticked]).toEqual([1, 2]);
    expect([...toggleAll(ticked, [1, 2])]).toEqual([]);
  });
});

test("an old entry for a preview does not claim an unsubscribe", () => {
  expect(describeAction("mail.unsubscribe_purge", { dry_run: true })).toBe(
    "Looked at unsubscribing",
  );
  expect(describeAction("mail.unsubscribe_purge", { dry_run: false })).toBe(
    "Unsubscribed and cleared old mail",
  );
});
