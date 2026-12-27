/* @vitest-environment jsdom */

import { act, renderHook } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { toast } from "sonner";

import type { ReaderNav } from "@/features/mailbox/readerNav";

import { NO_NEXT, useThreadSiblings } from "./useThreadSiblings";

vi.mock("sonner", () => ({
  toast: { info: vi.fn<(message: string) => void>() },
}));

afterEach(() => vi.clearAllMocks());

function nav(ids: string[], over: Partial<ReaderNav> = {}) {
  return {
    threadIds: () => ids,
    open: vi.fn<ReaderNav["open"]>(),
    close: vi.fn<ReaderNav["close"]>(),
    hasMore: true,
    loadingMore: false,
    loadMore: vi.fn<() => void>(),
    ...over,
  };
}

function reader(first: ReturnType<typeof nav>, threadId = "b") {
  return renderHook(({ value, id }) => useThreadSiblings(id, value), {
    initialProps: { value: first, id: threadId },
  });
}

function pressNext(step: (delta: 1) => boolean): boolean {
  let moved = false;
  act(() => {
    moved = step(1);
  });
  return moved;
}

test("Next on the last loaded conversation opens the first one of the next page", () => {
  const first = nav(["a", "b"]);
  const { result, rerender } = reader(first);
  expect(first.loadMore).toHaveBeenCalledTimes(1);

  const loading = nav(["a", "b"], { loadingMore: true });
  rerender({ value: loading, id: "b" });
  expect(pressNext(result.current.step)).toBe(true);
  expect(loading.loadMore).not.toHaveBeenCalled();
  expect(loading.open).not.toHaveBeenCalled();

  const second = nav(["a", "b", "c"]);
  rerender({ value: second, id: "b" });
  expect(second.open).toHaveBeenCalledExactlyOnceWith("c", {
    focusReader: true,
  });
});

test("a page that fails to load is asked for once, and the wait for it ends", () => {
  const first = nav(["a", "b"]);
  const { result, rerender } = reader(first);
  expect(first.loadMore).toHaveBeenCalledTimes(1);
  rerender({ value: nav(["a", "b"], { loadingMore: true }), id: "b" });
  pressNext(result.current.step);

  const failed = nav(["a", "b"]);
  rerender({ value: failed, id: "b" });
  expect(failed.loadMore).not.toHaveBeenCalled();
  expect(toast.info).toHaveBeenCalledTimes(1);

  const later = nav(["a", "b", "c"]);
  rerender({ value: later, id: "b" });
  expect(later.open).not.toHaveBeenCalled();
});

test("another list with the same count loads its own next page", () => {
  const { rerender } = reader(nav(["a", "b"]));
  const other = nav(["x", "y"]);
  rerender({ value: other, id: "y" });

  expect(other.loadMore).toHaveBeenCalledTimes(1);
});

test("a conversation that left the list while waiting opens nothing", () => {
  const { result, rerender } = reader(nav(["a", "b"], { loadingMore: true }));
  pressNext(result.current.step);
  const gone = nav(["a", "c"]);
  rerender({ value: gone, id: "b" });

  expect(gone.open).not.toHaveBeenCalled();
});

test("a next page with nothing in it says that was the last one", () => {
  const { result, rerender } = reader(nav(["a", "b"], { loadingMore: true }));
  pressNext(result.current.step);
  rerender({ value: nav(["a", "b"], { hasMore: false }), id: "b" });

  expect(toast.info).toHaveBeenCalledExactlyOnceWith(NO_NEXT);
  expect(result.current.step(1)).toBe(false);
});
