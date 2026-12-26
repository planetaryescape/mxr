import { describe, expect, test } from "vitest";

import type { MailboxResponse, MessageGroupView, MessageRowView } from "./types";
import { mergeMailboxPages } from "./useMailboxQuery";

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

  test("a conversation matched on two pages covers the messages of both", () => {
    const inbox = { ...row("m1", "t1"), message_ids: ["m1", "m2"], message_count: 2 };
    const trashed = {
      ...row("m9", "t1"),
      message_ids: ["m2", "m9"],
      message_count: 2,
      unread: true,
    };
    const merged = mergeMailboxPages(
      [
        page([{ id: "today", label: "Today", rows: [inbox] }], true, 1),
        page([{ id: "older", label: "Older", rows: [trashed] }], false, null),
      ],
      "threads",
    );
    expect(merged?.mailbox.groups.flatMap((group) => group.rows)).toEqual([
      expect.objectContaining({
        id: "m1",
        message_ids: ["m1", "m2", "m9"],
        message_count: 3,
        unread: true,
      }),
    ]);
  });
});
