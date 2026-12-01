/* @vitest-environment jsdom */

import { act, renderHook } from "@testing-library/react";
import { expect, test, vi } from "vitest";

import type { ReaderNav } from "@/features/mailbox/readerNav";

import { useThreadSiblings } from "./useThreadSiblings";

function nav(ids: string[], over: Partial<ReaderNav> = {}) {
  return {
    threadIds: () => ids,
    open: vi.fn<ReaderNav["open"]>(),
    close: vi.fn<ReaderNav["close"]>(),
    hasMore: true,
    loadMore: vi.fn<() => void>(),
    ...over,
  };
}

test("Next on the last loaded conversation opens the first one of the next page", () => {
  const first = nav(["a", "b"]);
  const { result, rerender } = renderHook(({ value }) => useThreadSiblings("b", value), {
    initialProps: { value: first },
  });
  expect(first.loadMore).toHaveBeenCalledTimes(1);

  let moved = false;
  act(() => {
    moved = result.current.step(1);
  });
  expect(moved).toBe(true);
  expect(first.open).not.toHaveBeenCalled();

  const second = nav(["a", "b", "c"]);
  rerender({ value: second });
  expect(second.open).toHaveBeenCalledExactlyOnceWith("c", { focusReader: true });
});

test("a page that cannot load is asked for once, not again and again", () => {
  const first = nav(["a", "b"]);
  const { rerender } = renderHook(({ value }) => useThreadSiblings("b", value), {
    initialProps: { value: first },
  });
  const again = nav(["a", "b"]);
  rerender({ value: again });

  expect(first.loadMore).toHaveBeenCalledTimes(1);
  expect(again.loadMore).not.toHaveBeenCalled();
});

test("Next at the real end says there is no more", () => {
  const { result } = renderHook(() => useThreadSiblings("b", nav(["a", "b"], { hasMore: false })));

  expect(result.current.step(1)).toBe(false);
});
