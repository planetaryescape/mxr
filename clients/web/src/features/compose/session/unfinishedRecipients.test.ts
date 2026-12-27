/* @vitest-environment jsdom */

import { beforeEach, describe, expect, test } from "vitest";

import type { ComposeDraftState } from "./composeDraft";
import {
  forgetUnfinished,
  keepUnfinished,
  unfinishedNames,
  withUnfinished,
} from "./unfinishedRecipients";

const draft = (to: string, draftId = "d1"): ComposeDraftState => ({
  draftId,
  draftPath: "/tmp/draft.md",
  revision: 2,
  rawContent: "",
  frontmatter: { to, cc: "", bcc: "", subject: "Plan", from: "", attach: [] },
  bodyMarkdown: "Hello",
  issues: [],
  accountId: "acct",
  kind: "new",
});

beforeEach(() => window.localStorage.clear());

describe("a name in To that has no address yet", () => {
  test("is back when the saved draft opens again", () => {
    keepUnfinished("d1", draft("ada@example.com, Sam").frontmatter);
    expect(withUnfinished(draft("ada@example.com")).frontmatter.to).toBe("ada@example.com, Sam");
    expect(withUnfinished(draft("ada@example.com", "d2")).frontmatter.to).toBe("ada@example.com");
  });

  test("stays away when the saved recipients changed in another place", () => {
    keepUnfinished("d1", draft("ada@example.com, Sam").frontmatter);
    expect(withUnfinished(draft("lin@example.com")).frontmatter.to).toBe("lin@example.com");
  });

  test.each([
    ["is finished", () => keepUnfinished("d1", draft("ada@example.com, sam@a.dev").frontmatter)],
    ["goes with a discarded draft", () => forgetUnfinished("d1")],
  ])("%s, and is no longer kept", (_what, end) => {
    keepUnfinished("d1", draft("ada@example.com, Sam").frontmatter);
    end();
    expect(window.localStorage).toHaveLength(0);
  });

  test("has a name to show in the list of drafts", () => {
    keepUnfinished("d1", draft("Alice Jones,").frontmatter);
    expect(unfinishedNames("d1")).toBe("Alice Jones");
    expect(unfinishedNames("d2")).toBe("");
  });

  test("a damaged store does not stop a draft from opening", () => {
    window.localStorage.setItem("mxr.compose.unfinishedRecipients", '[["d1",[1]],{"a":2}]');
    expect(withUnfinished(draft("ada@example.com")).frontmatter.to).toBe("ada@example.com");
  });
});
