import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { useComposeUi } from "@/features/compose/composeUiStore";
import { usePendingMailOps } from "@/features/mail-actions/pendingMailOps";
import type { MessageGroupView, MessageRowView } from "@/features/mailbox/types";
import { beginOwnChange, useOwnChanges, type ChangeScope } from "@/state/ownChangeStore";
import { useSelection } from "@/state/selectionStore";

import { useAdvanceOnRemoval } from "./useAdvanceOnRemoval";
import { letterIsOpen, useStayInGroups, useStayListed } from "./useStayOpen";

interface Props {
  ids: string[];
  openId: string | null;
  scope?: string;
}

const listed = (ids: string[]) =>
  ids.map((id) => ({ id, threadIds: [id], messageIds: [`${id}-message`] }));

function reader(initial: Props) {
  const onAdvance = vi.fn<(to: string, from: string | null) => void>();
  const onEmpty = vi.fn<(removed: string) => void>();
  const view = renderHook(
    ({ ids, openId, scope = "all" }: Props) => {
      const stay = useStayListed(listed(ids), { openId, scope });
      useAdvanceOnRemoval({
        ids: stay.items.map((item) => item.id),
        selectedId: openId,
        busy: letterIsOpen,
        onAdvance,
        onEmpty,
      });
      return stay;
    },
    { initialProps: initial },
  );
  return { ...view, onAdvance, onEmpty };
}

const row = (id: string): MessageRowView => ({
  id,
  kind: "thread",
  thread_id: id,
  provider_id: id,
  sender: id,
  subject: id,
  snippet: "",
  date: "",
  date_label: "",
  date_full: "",
  date_relative: "",
  unread: false,
  starred: false,
  has_attachments: false,
});
const groups = (shape: Record<string, string[]>): MessageGroupView[] =>
  Object.entries(shape).map(([id, rows]) => ({ id, label: id, rows: rows.map(row) }));
const shape = (held: readonly MessageGroupView[]) =>
  held.map((group) => [group.id, ...group.rows.map((item) => item.id)]);

const change = (scope?: ChangeScope) => act(() => beginOwnChange(scope).end());

function openLetter() {
  act(() =>
    useComposeUi.setState({
      intent: { key: "reply", title: "Reply", kind: "reply", messageId: "b-message" },
      surface: "inline",
    }),
  );
}

beforeEach(() => {
  vi.useFakeTimers();
  useOwnChanges.setState({ changes: [] });
  useSelection.getState().clear();
});
afterEach(() => {
  vi.useRealTimers();
  useComposeUi.setState({ intent: null });
});

describe("an open email that leaves its list", () => {
  test("stays open in its place when nobody here asked for it", () => {
    const { rerender, result, onAdvance, onEmpty } = reader({ ids: ["a", "b", "c"], openId: "b" });
    rerender({ ids: ["a", "c"], openId: "b" });
    expect(result.current.items.map((item) => item.id)).toEqual(["a", "b", "c"]);
    expect(result.current.isHeld("b")).toBe(true);
    rerender({ ids: [], openId: "b" });
    expect(onAdvance).not.toHaveBeenCalled();
    expect(onEmpty).not.toHaveBeenCalled();
  });

  test.each([
    ["its conversation", { threadIds: ["b"] }],
    ["its message", { messageIds: ["b-message"] }],
    ["a set that the change cannot name", undefined],
  ])("opens the next one after a change made here to %s", (_, scope) => {
    const { rerender, onAdvance } = reader({ ids: ["a", "b", "c"], openId: "b" });
    change(scope);
    rerender({ ids: ["a", "c"], openId: "b" });
    expect(onAdvance).toHaveBeenCalledExactlyOnceWith("c", "b");
  });

  test("stays open after a change made here to another email", () => {
    const { rerender, onAdvance } = reader({ ids: ["a", "b", "c"], openId: "b" });
    change({ messageIds: ["c-message"] });
    rerender({ ids: ["a"], openId: "b" });
    expect(onAdvance).not.toHaveBeenCalled();
  });

  test("does not start a chain when the next one is read and leaves too", () => {
    const { rerender, onAdvance } = reader({ ids: ["a", "b", "c", "d"], openId: "b" });
    vi.advanceTimersByTime(10);
    change();
    rerender({ ids: ["a", "c", "d"], openId: "b" });
    vi.advanceTimersByTime(10);
    rerender({ ids: ["a", "c", "d"], openId: "c" });
    rerender({ ids: ["a", "d"], openId: "c" });
    expect(onAdvance).toHaveBeenCalledExactlyOnceWith("c", "b");
  });

  test("moves on from its old place when it is archived after it left", () => {
    const { rerender, onAdvance } = reader({ ids: ["a", "b", "c"], openId: "b" });
    rerender({ ids: ["a", "c"], openId: "b" });
    change({ messageIds: ["b-message"] });
    rerender({ ids: ["a", "c"], openId: "b" });
    expect(onAdvance).toHaveBeenCalledExactlyOnceWith("c", "b");
  });

  test("an old change does not explain a later removal", () => {
    const { rerender, onAdvance } = reader({ ids: ["a", "b"], openId: "b" });
    change({ threadIds: ["b"] });
    vi.advanceTimersByTime(61_000);
    rerender({ ids: ["a"], openId: "b" });
    expect(onAdvance).not.toHaveBeenCalled();
  });

  test("an account switch does not carry it into the other account", () => {
    const { rerender, result } = reader({ ids: ["a", "b"], openId: "b" });
    rerender({ ids: ["x"], openId: "b", scope: "work" });
    expect(result.current.items.map((item) => item.id)).toEqual(["x"]);
  });
});

describe("while a letter is open", () => {
  test("a change that names no email leaves the letter alone", () => {
    const { rerender, onAdvance } = reader({ ids: ["a", "b", "c"], openId: "b" });
    openLetter();
    change();
    rerender({ ids: ["a", "c"], openId: "b" });
    expect(onAdvance).not.toHaveBeenCalled();
  });

  test("an email that comes back does not take the page from the letter", () => {
    const { rerender, onAdvance } = reader({ ids: ["a", "b", "c"], openId: "a" });
    change({ threadIds: ["a"] });
    rerender({ ids: ["b", "c"], openId: "a" });
    rerender({ ids: ["b", "c"], openId: "b" });
    openLetter();
    rerender({ ids: ["a", "b", "c"], openId: "b" });
    expect(onAdvance).toHaveBeenCalledExactlyOnceWith("b", "a");
  });
});

describe("rows in groups", () => {
  const list = (keepOpened: boolean) =>
    renderHook(
      ({ now, openId }: { now: MessageGroupView[]; openId: string | null }) =>
        useStayInGroups(now, { openId, scope: "search", keepOpened }),
      { initialProps: { now: groups({ today: ["a"], older: ["b", "c"] }), openId: "a" } },
    );

  test("the open email keeps its row and its heading", () => {
    const { rerender, result } = list(false);
    rerender({ now: groups({ older: ["b", "c"] }), openId: "a" });
    expect(shape(result.current)).toEqual([
      ["today", "a"],
      ["older", "b", "c"],
    ]);
    rerender({ now: groups({ older: ["b", "c"] }), openId: "b" });
    expect(shape(result.current)).toEqual([["older", "b", "c"]]);
  });

  test("a search keeps each email that was opened, until it is archived here", () => {
    const { rerender, result } = list(true);
    rerender({ now: groups({ older: ["b", "c"] }), openId: "b" });
    rerender({ now: groups({ older: ["c"] }), openId: "c" });
    expect(shape(result.current)).toEqual([
      ["today", "a"],
      ["older", "b", "c"],
    ]);
    change({ messageIds: ["a"] });
    expect(shape(result.current)).toEqual([["older", "b", "c"]]);
  });

  test.each(["archive", "trash", "spam"] as const)(
    "undo of %s puts an opened email back in its place",
    (action) => {
      const { rerender, result } = list(true);
      rerender({ now: groups({ older: ["b", "c"] }), openId: "b" });
      let gone: ReturnType<typeof beginOwnChange>;
      act(() => {
        gone = beginOwnChange({ threadIds: ["b"] });
        usePendingMailOps.getState().add({ id: "op", action, messageIds: new Set(["b"]) });
        gone.end();
      });
      act(() => usePendingMailOps.getState().remove("op"));
      rerender({ now: groups({ older: ["c"] }), openId: "c" });
      expect(shape(result.current)).toEqual([
        ["today", "a"],
        ["older", "c"],
      ]);
      act(() => gone.forget());
      expect(shape(result.current)).toEqual([
        ["today", "a"],
        ["older", "b", "c"],
      ]);
    },
  );

  test("a ticked email keeps its row until it is unticked", () => {
    const { rerender, result } = list(false);
    act(() => useSelection.getState().selectMany(["thread-a"]));
    rerender({ now: groups({ older: ["b", "c"] }), openId: "b" });
    expect(shape(result.current)).toEqual([
      ["today", "a"],
      ["older", "b", "c"],
    ]);
    act(() => useSelection.getState().clear());
    expect(shape(result.current)).toEqual([["older", "b", "c"]]);
  });

  test("a ticked email that is archived here leaves at once", () => {
    const { rerender, result } = list(false);
    act(() => useSelection.getState().selectMany(["thread-a", "thread-b"]));
    change({ threadIds: ["a"] });
    rerender({ now: groups({ older: ["b", "c"] }), openId: "b" });
    expect(shape(result.current)).toEqual([["older", "b", "c"]]);
  });

  test("a row that moved to another heading is not shown two times", () => {
    const { rerender, result } = list(false);
    rerender({ now: groups({ older: ["a", "b", "c"] }), openId: "a" });
    expect(shape(result.current)).toEqual([["older", "a", "b", "c"]]);
  });
});
