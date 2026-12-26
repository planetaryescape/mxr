import { QueryClient } from "@tanstack/react-query";
import { describe, expect, test } from "vitest";

import type { MailboxResponse, MessageGroupView, MessageRowView } from "./types";
import {
  hasOldPageInView,
  isLastPageOld,
  markPagesChanged,
  mergeMailboxPages,
  reloadPages,
  type MailboxPage,
} from "./mailboxPages";

function row(id: string, threadId: string): MessageRowView {
  return {
    id,
    kind: "thread",
    thread_id: threadId,
    provider_id: id,
    sender: "Ada",
    subject: id,
    snippet: "",
    date: "2026-09-26T10:00:00Z",
    date_label: "",
    date_full: "",
    date_relative: "",
    unread: false,
    starred: false,
    has_attachments: false,
  };
}

async function loadAll(
  readPage: (offset: number) => Promise<MailboxPage>,
  offset = 0,
): Promise<MailboxPage[]> {
  const first = { ...(await readPage(offset)), read: 1 };
  const next = first.mailbox.next_offset;
  return typeof next === "number" ? [first, ...(await loadAll(readPage, next))] : [first];
}

const inOrder = <T>(items: readonly T[], run: (item: T) => Promise<void>) =>
  items.reduce((done, item) => done.then(() => run(item)), Promise.resolve());

function page(groups: MessageGroupView[], hasMore: boolean, nextOffset: number | null) {
  return {
    mailbox: {
      lensLabel: "Inbox",
      view: "threads",
      counts: { total: 4 },
      has_more: hasMore,
      next_offset: nextOffset,
      groups,
    },
  } satisfies MailboxResponse;
}

function ids(merged: MailboxResponse | undefined) {
  return merged?.mailbox.groups.map((group) => [group.id, group.rows.map((item) => item.id)]);
}

describe("mergeMailboxPages", () => {
  test("a conversation matched on two pages covers the messages of both, but not of an older read", () => {
    const inbox = { ...row("m1", "t1"), message_ids: ["m1", "m2"], message_count: 2 };
    const trashed = { ...row("m9", "t1"), message_ids: ["m2", "m9"], unread: true };
    const first = page([{ id: "today", label: "Today", rows: [inbox] }], true, 1);
    const second = page([{ id: "older", label: "Older", rows: [trashed] }], false, null);
    const rowsOf = (pages: MailboxPage[]) =>
      mergeMailboxPages(pages, "threads")?.mailbox.groups.flatMap((group) => group.rows);
    expect(rowsOf([first, second])).toEqual([
      expect.objectContaining({
        id: "m1",
        message_ids: ["m1", "m2", "m9"],
        message_count: 3,
        unread: true,
      }),
    ]);
    expect(
      rowsOf([
        { ...first, read: 2 },
        { ...second, read: 1 },
      ]),
    ).toEqual([inbox]);
  });

  test("a thread that shifts onto the next page appears once", () => {
    const first = page(
      [{ id: "today", label: "Today", rows: [row("m1", "t1"), row("m2", "t2")] }],
      true,
      2,
    );
    const second = page(
      [
        { id: "today", label: "Today", rows: [row("m2b", "t2"), row("m3", "t3")] },
        { id: "older", label: "Older", rows: [row("m4", "t4")] },
      ],
      false,
      null,
    );

    const merged = mergeMailboxPages([first, second], "threads");

    expect(ids(merged)).toEqual([
      ["today", ["m1", "m2", "m3"]],
      ["older", ["m4"]],
    ]);
    expect(merged?.mailbox.has_more).toBe(false);
    expect(merged?.mailbox.next_offset).toBeNull();
  });
});

const names = (from: number, to: number) =>
  Array.from({ length: to - from }, (_, index) => `t${from + index}`);

describe("reloadPages", () => {
  const SIZE = 150;
  function server(initial: string[]) {
    const state = { list: initial, reads: [] as number[] };
    const readPage = async (offset: number) => {
      state.reads.push(offset);
      const rows = state.list.slice(offset, offset + SIZE).map((id) => row(id, id));
      const more = offset + SIZE < state.list.length;
      return page([{ id: "all", label: "All", rows }], more, more ? offset + SIZE : null);
    };
    return { state, readPage };
  }

  const shownIds = (pages: MailboxPage[]) =>
    mergeMailboxPages(pages, "threads")!.mailbox.groups.flatMap((group) =>
      group.rows.map((item) => item.id),
    );

  async function reloadAfter(
    before: string[],
    after: string[],
    view: string[],
    pages?: MailboxPage[],
  ) {
    const { state, readPage } = server(before);
    const loaded = pages ?? (await loadAll(readPage));
    state.list = after;
    state.reads = [];
    const reloaded = await reloadPages({
      pages: loaded,
      mode: "threads",
      view,
      changed: true,
      readPage,
    });
    return { reloaded, reads: state.reads, state, readPage };
  }

  test.each([
    ["the first page", 10],
    ["a middle page", 1_575],
    ["the last page", 3_700],
  ])("archiving one row on %s reads only the page in view", async (_, at) => {
    const before = names(0, 3_745);
    const after = before.toSpliced(at, 1);
    const { reloaded, reads } = await reloadAfter(before, after, [`t${at}`]);

    expect(reads.length).toBeLessThanOrEqual(2);
    expect(shownIds(reloaded)).toEqual(after);
  });

  test("a list of a few pages is read again whole, so its count is true", async () => {
    const all = names(0, 239);
    const { state, readPage } = server(all);
    const loaded = await loadAll(readPage);
    state.list = all.filter((_, index) => index % 9 !== 0);
    const changed = { mode: "threads", view: ["t1"], changed: true, readPage } as const;
    const partly = await reloadPages({ pages: loaded, ...changed });
    state.list = all;
    const whole = await reloadPages({ pages: partly, ...changed });
    expect(shownIds(whole)).toEqual(all);
    expect(isLastPageOld(whole)).toBe(false);
  });

  test("undo puts the row back where it was", async () => {
    const all = names(0, 600);
    const archived = all.toSpliced(200, 1);
    const { reloaded, state, readPage } = await reloadAfter(all, archived, ["t200"]);
    state.list = all;
    const undone = await reloadPages({
      pages: reloaded,
      mode: "threads",
      view: ["t201"],
      changed: true,
      readPage,
    });
    expect(shownIds(undone)).toEqual(all);
  });

  test("mail that arrives while a later page is in view moves no row out of the list", async () => {
    const before = names(0, 900);
    const after = ["new1", "new2", "new3", ...before];
    const { reloaded, reads, readPage } = await reloadAfter(before, after, ["t525"]);
    expect(reads).toEqual([450]);
    expect(shownIds(reloaded)).toEqual(before);

    const atTop = await reloadPages({
      pages: reloaded,
      mode: "threads",
      view: ["t0"],
      changed: false,
      readPage,
    });
    expect(shownIds(atTop)).toEqual(after);
  });

  test("reading to the end reads each old page, not only those in view", async () => {
    const before = names(0, 900);
    const after = before.toSpliced(700, 1);
    const { reloaded, state, readPage } = await reloadAfter(before, after, ["t0"]);
    expect(isLastPageOld(reloaded)).toBe(true);

    state.reads = [];
    const whole = await reloadPages({
      pages: reloaded,
      mode: "threads",
      view: ["t0"],
      changed: false,
      toEnd: true,
      readPage,
    });
    expect(isLastPageOld(whole)).toBe(false);
    expect(state.reads).toEqual([150, 300, 450, 600, 750]);
    expect(shownIds(whole)).toEqual(after);
  });

  test("rows another client removed above the view leave once their page is in view", async () => {
    const before = names(0, 900);
    const after = before.toSpliced(20, 5);
    const { reloaded, readPage } = await reloadAfter(before, after, ["t525"]);
    expect(shownIds(reloaded)).toEqual(before);

    expect(hasOldPageInView(reloaded, "threads", ["t10"])).toBe(true);
    const atTop = await reloadPages({
      pages: reloaded,
      mode: "threads",
      view: ["t10"],
      changed: false,
      readPage,
    });
    expect(shownIds(atTop)).toEqual(after);
    expect(hasOldPageInView(atTop, "threads", ["t10"])).toBe(false);
  });

  test("a conversation that jumps to the top keeps every other row", async () => {
    const before = names(0, 900);
    const after = ["t700", ...before.filter((id) => id !== "t700")];
    const { reloaded, reads } = await reloadAfter(before, after, ["t3"]);
    expect(reads).toEqual([0]);
    expect(shownIds(reloaded)).toEqual(after);
  });

  test("a change larger than a page reads every page again", async () => {
    const before = names(0, 900);
    const after = names(400, 900);
    const { reloaded } = await reloadAfter(before, after, ["t10"]);
    expect(shownIds(reloaded)).toEqual(after);
  });

  test("a page with a changed row is read again out of view", async () => {
    const before = names(0, 900);
    const after = before.filter((id) => id !== "t10" && id !== "t700");
    const { state, readPage } = server(before);
    const qc = new QueryClient();
    qc.setQueryData(["mailbox", {}], { pages: await loadAll(readPage), pageParams: [] });
    state.list = after;
    markPagesChanged(qc, ["t10", "t700"]);
    const reloaded = await reloadPages({
      pages: qc.getQueryData<{ pages: MailboxPage[] }>(["mailbox", {}])!.pages,
      mode: "threads",
      view: ["t11"],
      changed: true,
      readPage,
    });
    expect(shownIds(reloaded)).toEqual(after);
  });

  test("random changes and scrolling end with the server's list and no repeated row", async () => {
    let seed = 7;
    const random = (below: number) => {
      seed = (seed * 48_271) % 2_147_483_647;
      return seed % below;
    };
    const { state, readPage } = server(names(0, 1_500));
    let pages = await loadAll(readPage);
    const reload = async (at: number, changed: boolean) => {
      const shown = shownIds(pages);
      const view = shown.slice(at, at + 15);
      if (!changed && !hasOldPageInView(pages, "threads", view)) return;
      pages = await reloadPages({ pages, mode: "threads", view, changed, readPage });
    };
    await inOrder([...Array(60).keys()], async (step) => {
      const at = random(state.list.length);
      const kind = random(3);
      if (kind === 0) state.list = state.list.toSpliced(at, 1 + random(4));
      else if (kind === 1) state.list = [`new${step}`, ...state.list];
      else state.list = [state.list[at]!, ...state.list.toSpliced(at, 1)];
      await reload(random(shownIds(pages).length), true);
      const shown = shownIds(pages);
      expect(new Set(shown).size).toBe(shown.length);
    });
    const scrollFrom = async (at: number): Promise<void> => {
      if (at >= shownIds(pages).length) return;
      await inOrder([1, 2, 3], () => reload(at, false));
      await scrollFrom(at + 20);
    };
    await scrollFrom(0);
    const shown = shownIds(pages);
    expect(shown).toEqual(state.list.slice(0, shown.length));
  });
});
