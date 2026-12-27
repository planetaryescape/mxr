import { QueryClient } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { beginMailChange, onMailChangedEvent } from "./mailQueryInvalidation";

describe("reloading mail after a change", () => {
  let qc: QueryClient;
  let reloads: number;

  beforeEach(() => {
    vi.useFakeTimers();
    qc = new QueryClient();
    reloads = 0;
    vi.spyOn(qc, "invalidateQueries").mockImplementation(async () => {
      reloads += 1;
    });
  });
  afterEach(() => vi.useRealTimers());

  test("a change and its event reload mail once, with the answer first", async () => {
    const change = beginMailChange(qc);
    await vi.advanceTimersByTimeAsync(40);
    const settled = change.settled();
    await vi.advanceTimersByTimeAsync(250);
    expect(reloads).toBe(0);

    onMailChangedEvent(qc);
    await vi.advanceTimersByTimeAsync(0);
    await settled;
    await vi.advanceTimersByTimeAsync(10_000);
    expect(reloads).toBe(1);
  });

  test("a change and its event reload mail once, with the event first", async () => {
    const change = beginMailChange(qc);
    await vi.advanceTimersByTimeAsync(290);
    onMailChangedEvent(qc);
    await vi.advanceTimersByTimeAsync(600);
    expect(reloads).toBe(0);

    const settled = change.settled();
    await vi.advanceTimersByTimeAsync(0);
    await settled;
    await vi.advanceTimersByTimeAsync(10_000);
    expect(reloads).toBe(1);
  });

  test("a change reloads mail when no event comes", async () => {
    const settled = beginMailChange(qc).settled();
    await vi.advanceTimersByTimeAsync(700);
    await settled;
    expect(reloads).toBe(1);
  });

  test("an undo holds the lists until it ends, then reloads them once", async () => {
    onMailChangedEvent(qc);
    const undo = beginMailChange(qc, { holdLists: true });
    await vi.advanceTimersByTimeAsync(3_000);
    onMailChangedEvent(qc);
    await vi.advanceTimersByTimeAsync(9_000);
    expect(reloads).toBe(0);

    const settled = undo.settled();
    await vi.advanceTimersByTimeAsync(0);
    await settled;
    await vi.advanceTimersByTimeAsync(10_000);
    expect(reloads).toBe(1);
  });

  test("an action that an undo follows does not wait for that undo", async () => {
    const action = beginMailChange(qc);
    let ended = false;
    void action.settled().then(() => (ended = true));
    const undo = beginMailChange(qc, { holdLists: true });
    await vi.advanceTimersByTimeAsync(0);
    expect(ended).toBe(true);
    await vi.advanceTimersByTimeAsync(6_000);
    expect(reloads).toBe(0);

    let undone = false;
    void undo.settled().then(() => (undone = true));
    expect(undone).toBe(false);
    await vi.advanceTimersByTimeAsync(700);
    expect(undone).toBe(true);
    expect(reloads).toBe(1);
  });

  test("an undo that fails still shows the mail that changed meanwhile", async () => {
    const undo = beginMailChange(qc, { holdLists: true });
    onMailChangedEvent(qc);
    await vi.advanceTimersByTimeAsync(5_000);
    expect(reloads).toBe(0);
    undo.abandoned();
    await vi.advanceTimersByTimeAsync(2_000);
    expect(reloads).toBe(1);
  });

  test("an undo that gets no answer stops holding the lists after 30 seconds", async () => {
    const undo = beginMailChange(qc, { holdLists: true });
    onMailChangedEvent(qc);
    await vi.advanceTimersByTimeAsync(29_000);
    expect(reloads).toBe(0);
    await vi.advanceTimersByTimeAsync(3_000);
    expect(reloads).toBe(1);

    undo.abandoned();
    const next = beginMailChange(qc, { holdLists: true });
    onMailChangedEvent(qc);
    await vi.advanceTimersByTimeAsync(5_000);
    expect(reloads).toBe(1);
    next.abandoned();
  });

  test("mail another client changed appears while a long change still runs", async () => {
    beginMailChange(qc);
    onMailChangedEvent(qc);
    await vi.advanceTimersByTimeAsync(2_000);
    expect(reloads).toBe(1);
  });

  test("an event after the reload reloads mail again", async () => {
    const settled = beginMailChange(qc).settled();
    onMailChangedEvent(qc);
    await vi.advanceTimersByTimeAsync(0);
    await settled;
    onMailChangedEvent(qc);
    await vi.advanceTimersByTimeAsync(250);
    expect(reloads).toBe(2);
  });
});
