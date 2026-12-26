import { describe, expect, test } from "vitest";

import { buildActionContext } from "./context";
import { primaryHints, shortcutSections, withSecondKeys } from "./hints";
import type { ActionScope } from "./types";

function context(scopeStack: ActionScope[], openThreadId: string | null = null) {
  return buildActionContext({
    path: "/m/inbox",
    activePane: "mailbox",
    scopeStack,
    selectionCount: 0,
    accountCount: 1,
    openThreadId,
  });
}

describe("primaryHints", () => {
  test.each([
    ["the mail list", context(["list"])],
    ["the reader over the list", context(["list", "reader"], "thread-1")],
    ["todos", context(["todo"])],
    ["no pane", context([])],
  ])("matches the first live hints of the shortcut sections in %s", (_name, ctx) => {
    const live = shortcutSections(ctx)
      .flatMap((section) => section.hints)
      .filter((hint) => hint.live)
      .filter((hint, at, all) => all.findIndex((other) => other.label === hint.label) === at);

    expect(live.length).toBeGreaterThan(0);
    expect(primaryHints(ctx, 5)).toEqual(live.slice(0, 5));
    expect(primaryHints(ctx, 2)).toEqual(live.slice(0, 2));
    expect(primaryHints(ctx, 0)).toEqual([]);
  });

  test("names undo once, although two keys do it", () => {
    const labels = primaryHints(context([]), 50).map((hint) => hint.label);

    expect(labels.filter((label) => label === "Undo last action")).toHaveLength(1);
    expect(new Set(labels).size).toBe(labels.length);
  });
});

test("help shows one entry with both keys that undo", () => {
  const everywhere = shortcutSections(context([])).find(({ id }) => id === "global-Everywhere");
  const undo = withSecondKeys(everywhere?.hints ?? []).filter(
    ({ label }) => label === "Undo last action",
  );

  expect(undo.map(({ keys }) => keys)).toEqual([["u", "Ctrl+Z", "z"]]);
});
