/* @vitest-environment jsdom */

import { afterEach, beforeEach, expect, test } from "vitest";

import { clearToken, setToken } from "@/lib/tokenStorage";

import {
  clearAllUnsavedDraftCopies,
  clearUnsavedDraftCopiesForAccount,
  forgetAllUnsavedDraftCopies,
  forgetUnsavedDraftCopy,
  keepUnsavedDraftCopy,
  readUnsavedDraftCopies,
  resetTabIdForTest,
  UNSAVED_COPY_TTL_MS,
  unsavedComparableFingerprint,
} from "./unsavedDraftText";

function frontmatter(
  overrides: Partial<{ to: string; cc: string; bcc: string; subject: string; from: string }> = {},
) {
  return {
    to: "alice@example.com",
    cc: "",
    bcc: "",
    subject: "Plan",
    from: "me@example.com",
    ...overrides,
  };
}

beforeEach(() => {
  window.localStorage.clear();
  resetTabIdForTest("tab-a");
});

afterEach(() => {
  window.localStorage.clear();
});

test("keeps unsaved text keyed by draft and base revision across reload", () => {
  const baseFm = frontmatter();
  const baseFp = unsavedComparableFingerprint({ frontmatter: baseFm, bodyMarkdown: "Saved line" });
  keepUnsavedDraftCopy({
    draftId: "draft-1",
    baseRevision: 2,
    baseFingerprint: baseFp,
    baseBody: "Saved line",
    accountId: "acc-1",
    frontmatter: baseFm,
    bodyMarkdown: "Saved line\nUnsaved line",
  });

  resetTabIdForTest("tab-reloaded");
  const copies = readUnsavedDraftCopies("draft-1");
  expect(copies).toHaveLength(1);
  expect(copies[0]).toMatchObject({
    draftId: "draft-1",
    baseRevision: 2,
    bodyMarkdown: "Saved line\nUnsaved line",
  });
});

test("confirmed save removes only this tab's copy, while send and discard remove all copies", () => {
  const fm = frontmatter();
  const baseFp = unsavedComparableFingerprint({ frontmatter: fm, bodyMarkdown: "Base" });
  keepUnsavedDraftCopy({
    draftId: "draft-1",
    baseRevision: 1,
    baseFingerprint: baseFp,
    baseBody: "Base",
    accountId: "acc-1",
    frontmatter: fm,
    bodyMarkdown: "From tab A",
    tabId: "tab-a",
  });
  keepUnsavedDraftCopy({
    draftId: "draft-1",
    baseRevision: 1,
    baseFingerprint: baseFp,
    baseBody: "Base",
    accountId: "acc-1",
    frontmatter: fm,
    bodyMarkdown: "From tab B",
    tabId: "tab-b",
  });

  expect(readUnsavedDraftCopies("draft-1")).toHaveLength(2);

  forgetUnsavedDraftCopy("draft-1", "tab-a");
  expect(readUnsavedDraftCopies("draft-1").map((c) => c.bodyMarkdown)).toEqual(["From tab B"]);

  forgetAllUnsavedDraftCopies("draft-1");
  expect(readUnsavedDraftCopies("draft-1")).toEqual([]);
});

test("re-matching base text removes the stored copy", () => {
  const fm = frontmatter();
  const baseFp = unsavedComparableFingerprint({ frontmatter: fm, bodyMarkdown: "Same" });
  keepUnsavedDraftCopy({
    draftId: "draft-1",
    baseRevision: 1,
    baseFingerprint: baseFp,
    baseBody: "Same",
    accountId: "acc-1",
    frontmatter: fm,
    bodyMarkdown: "Changed",
  });
  expect(readUnsavedDraftCopies("draft-1")).toHaveLength(1);

  keepUnsavedDraftCopy({
    draftId: "draft-1",
    baseRevision: 1,
    baseFingerprint: baseFp,
    baseBody: "Same",
    accountId: "acc-1",
    frontmatter: fm,
    bodyMarkdown: "Same",
  });
  expect(readUnsavedDraftCopies("draft-1")).toEqual([]);
});

test("expires stale local copies after TTL", () => {
  const fm = frontmatter();
  const baseFp = unsavedComparableFingerprint({ frontmatter: fm, bodyMarkdown: "" });
  const t0 = 1_700_000_000_000;
  keepUnsavedDraftCopy({
    draftId: "draft-old",
    baseRevision: 1,
    baseFingerprint: baseFp,
    baseBody: "",
    accountId: "acc-1",
    frontmatter: fm,
    bodyMarkdown: "Stale text",
    now: t0,
  });

  expect(readUnsavedDraftCopies("draft-old", t0 + UNSAVED_COPY_TTL_MS - 1)).toHaveLength(1);
  expect(readUnsavedDraftCopies("draft-old", t0 + UNSAVED_COPY_TTL_MS + 1)).toEqual([]);
});

test("clears copies on account removal and on sign-out / token clear", () => {
  const fm = frontmatter();
  const baseFp = unsavedComparableFingerprint({ frontmatter: fm, bodyMarkdown: "" });
  keepUnsavedDraftCopy({
    draftId: "draft-a",
    baseRevision: 1,
    baseFingerprint: baseFp,
    baseBody: "",
    accountId: "acc-1",
    frontmatter: fm,
    bodyMarkdown: "Private A",
  });
  keepUnsavedDraftCopy({
    draftId: "draft-b",
    baseRevision: 1,
    baseFingerprint: baseFp,
    baseBody: "",
    accountId: "acc-2",
    frontmatter: fm,
    bodyMarkdown: "Private B",
  });

  clearUnsavedDraftCopiesForAccount("acc-1");
  expect(readUnsavedDraftCopies("draft-a")).toEqual([]);
  expect(readUnsavedDraftCopies("draft-b")).toHaveLength(1);

  setToken("tok-1");
  keepUnsavedDraftCopy({
    draftId: "draft-c",
    baseRevision: 1,
    baseFingerprint: baseFp,
    baseBody: "",
    accountId: "acc-2",
    frontmatter: fm,
    bodyMarkdown: "Private C",
  });
  clearToken();
  expect(readUnsavedDraftCopies("draft-b")).toEqual([]);
  expect(readUnsavedDraftCopies("draft-c")).toEqual([]);

  keepUnsavedDraftCopy({
    draftId: "draft-d",
    baseRevision: 1,
    baseFingerprint: baseFp,
    baseBody: "",
    accountId: "acc-2",
    frontmatter: fm,
    bodyMarkdown: "Private D",
  });
  clearAllUnsavedDraftCopies();
  expect(readUnsavedDraftCopies("draft-d")).toEqual([]);
});
