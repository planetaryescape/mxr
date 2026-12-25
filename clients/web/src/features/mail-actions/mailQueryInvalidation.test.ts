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
