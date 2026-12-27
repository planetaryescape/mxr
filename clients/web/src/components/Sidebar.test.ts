import { describe, expect, test } from "vitest";

import type { Rail } from "@/features/modes/rail";

import { screenerEntry } from "./Sidebar";

function rail(screener: Partial<Rail["more"][number]>): Rail {
  return {
    generated_at: "2026-12-25T00:00:00Z",
    entries: [],
    more: [
      { id: "snoozed", name: "Snoozed" },
      { id: "screener", name: "Screener", ...screener },
    ],
  };
}

describe("the Screener in the sidebar", () => {
  test("shows how many senders wait and opens the account they wait in", () => {
    const entry = screenerEntry(rail({ count: 19, account_id: "work" }), null);
    expect(entry).toMatchObject({ count: 19, search: { account: "work" } });
    expect(entry?.hint).toContain("19 new senders");
  });

  test("says nothing about other accounts when one is picked", () => {
    expect(screenerEntry(rail({ count: 2, account_id: "work" }), "work")?.hint).toBeUndefined();
  });

  test("has no count when nobody waits, or when an older mxr sends none", () => {
    expect(screenerEntry(rail({ count: 0 }), null)).toBeNull();
    expect(screenerEntry(rail({}), null)).toBeNull();
  });
});
