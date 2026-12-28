/* @vitest-environment node */

import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { runLatestUndo, useUndo } from "./undoStore";

beforeEach(() => {
  vi.useFakeTimers();
  useUndo.setState({ lastUndoAt: 0, pendingSends: [], sentAt: 0 });
  useUndo.getState().clear();
});

afterEach(() => vi.useRealTimers());

function change(name: string, undone: string[], expiresAt?: number) {
  const run = async () => {
    useUndo.getState().retireUndo(run);
    undone.push(name);
    return true;
  };
  useUndo.getState().recordUndo(run, name, expiresAt);
  return run;
}

describe("undo, one step at a time", () => {
  test("each press takes back the change before it", () => {
    const undone: string[] = [];
    change("first", undone);
    change("second", undone);
    change("third", undone);

    expect([runLatestUndo(), runLatestUndo(), runLatestUndo(), runLatestUndo()]).toEqual([
      "mail",
      "mail",
      "mail",
      null,
    ]);
    expect(undone).toEqual(["third", "second", "first"]);
  });

  test("a change from more than a minute ago stays", () => {
    const undone: string[] = [];
    change("old", undone);
    vi.advanceTimersByTime(61_000);
    change("new", undone);

    runLatestUndo();
    expect(runLatestUndo()).toBeNull();
    expect(undone).toEqual(["new"]);
  });

  test("a change that cannot be undone ends the way back", () => {
    const undone: string[] = [];
    change("archive", undone);
    useUndo.getState().recordNoUndo();
    change("star", undone);

    runLatestUndo();
    expect(runLatestUndo()).toBeNull();
    expect(undone).toEqual(["star"]);
  });

  test("a change that mxr answers late keeps its place", () => {
    const undone: string[] = [];
    const slow = change("slow, not answered", undone);
    change("fast", undone);
    const answered = async () => {
      useUndo.getState().retireUndo(answered);
      undone.push("slow, answered");
      return true;
    };
    useUndo.getState().replaceUndo(slow, answered, "slow", Date.now() + 60_000);

    runLatestUndo();
    runLatestUndo();
    expect(undone).toEqual(["fast", "slow, answered"]);
  });

  test("a late answer without undo also ends the way back to older changes", () => {
    const undone: string[] = [];
    change("oldest", undone);
    const slow = change("slow", undone);
    change("fast", undone);
    useUndo.getState().recordNoUndo(slow);

    runLatestUndo();
    expect(runLatestUndo()).toBeNull();
    expect(undone).toEqual(["fast"]);
  });

  test("an email sent after an older change is cancelled before that change is undone", () => {
    const undone: string[] = [];
    change("archive", undone);
    vi.advanceTimersByTime(1000);
    const cancel = () => {
      useUndo.getState().dropPendingSend(cancel);
      undone.push("send");
    };
    useUndo.getState().addPendingSend(cancel);
    vi.advanceTimersByTime(1000);
    change("star", undone);

    expect([runLatestUndo(), runLatestUndo(), runLatestUndo()]).toEqual(["mail", "send", "mail"]);
    expect(undone).toEqual(["star", "send", "archive"]);
  });

  test("an email that has left is named once before an older change is undone", () => {
    const undone: string[] = [];
    change("archive", undone);
    vi.advanceTimersByTime(1000);
    useUndo.getState().noteSent(Date.now());
    vi.advanceTimersByTime(1000);
    change("star", undone);

    expect([runLatestUndo(), runLatestUndo(), runLatestUndo()]).toEqual(["mail", "sent", "mail"]);
    expect(undone).toEqual(["star", "archive"]);
  });

  test("an email that left more than a minute ago is not named", () => {
    useUndo.getState().noteSent(Date.now());
    vi.advanceTimersByTime(61_000);
    expect(runLatestUndo()).toBeNull();
  });

  test("a late answer to an earlier action does not hijack u from an active send countdown", () => {
    const undone: string[] = [];
    const starClaim = change("star pending", undone);
    vi.advanceTimersByTime(500);
    const cancel = () => {
      useUndo.getState().dropPendingSend(cancel);
      undone.push("send");
    };
    useUndo.getState().addPendingSend(cancel);
    vi.advanceTimersByTime(500);
    const starUndo = async () => {
      useUndo.getState().retireUndo(starUndo);
      undone.push("star answered");
      return true;
    };
    useUndo.getState().replaceUndo(starClaim, starUndo, "mut-star", Date.now() + 60_000);

    expect([runLatestUndo(), runLatestUndo()]).toEqual(["send", "mail"]);
    expect(undone).toEqual(["send", "star answered"]);
  });
});
