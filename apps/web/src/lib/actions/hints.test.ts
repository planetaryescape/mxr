import { describe, expect, test } from "vitest";

import { buildActionContext } from "./context";
import { primaryHints, shortcutSections } from "./hints";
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
      .filter((hint) => hint.live);

    expect(live.length).toBeGreaterThan(0);
    expect(primaryHints(ctx, 5)).toEqual(live.slice(0, 5));
    expect(primaryHints(ctx, 2)).toEqual(live.slice(0, 2));
    expect(primaryHints(ctx, 0)).toEqual([]);
  });
});
