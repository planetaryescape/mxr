/* @vitest-environment node */

import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { runLatestUndo, useUndo } from "./undoStore";

beforeEach(() => {
  useUndo.setState({
    lastUndo: null,
    lastUndoAt: 0,
    lastMutationId: null,
    pendingSendCancel: null,
    pendingSendAt: 0,
  });
});

afterEach(() => {
  vi.useRealTimers();
});

describe("undo ordering", () => {
  test("a new registration without a deadline clears the previous deadline", () => {
    vi.useFakeTimers();
    const undo = vi.fn<() => Promise<boolean>>(async () => true);
    useUndo.getState().recordUndo(undo, "mut-archive", Date.now() + 60_000);
    vi.advanceTimersByTime(60_000);
    useUndo.getState().recordUndo(undo);

    expect(runLatestUndo()).toBe("mail");
    expect(undo).toHaveBeenCalledTimes(1);
  });

  test("a newer change without undo stops u reaching back to an older archive", () => {
    const undoArchive = vi.fn<() => Promise<boolean>>(async () => true);
    useUndo.getState().recordUndo(undoArchive, "mut-archive");
    useUndo.getState().recordNoUndo();

    expect(runLatestUndo()).toBeNull();
    expect(undoArchive).not.toHaveBeenCalled();
  });
});
