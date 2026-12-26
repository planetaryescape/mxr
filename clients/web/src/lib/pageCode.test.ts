import { QueryClient } from "@tanstack/react-query";
import type { AnyRouter } from "@tanstack/react-router";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { afterFirstData } from "./pageCode";

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("requestIdleCallback", (run: () => void) => setTimeout(run, 0));
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

function openPage(dataMs: number) {
  const rendered = new Set<() => void>();
  const router = {
    state: { status: "pending" },
    subscribe: (_event: string, listener: () => void) => {
      rendered.add(listener);
      return () => rendered.delete(listener);
    },
  };
  const queryClient = new QueryClient();
  const preload = vi.fn<() => void>();
  const stop = afterFirstData(router as unknown as AnyRouter, queryClient, preload);
  const showPage = () => {
    router.state.status = "idle";
    for (const listener of rendered) listener();
    void queryClient.fetchQuery({
      queryKey: ["mailbox"],
      queryFn: () => new Promise((resolve) => setTimeout(() => resolve("mail"), dataMs)),
    });
  };
  return { preload, showPage, stop };
}

test("other code waits for the page and its first data", async () => {
  const { preload, showPage } = openPage(1_000);
  await vi.advanceTimersByTimeAsync(2_000);
  expect(preload).not.toHaveBeenCalled();
  showPage();
  await vi.advanceTimersByTimeAsync(1_000);
  expect(preload).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(300);
  expect(preload).toHaveBeenCalledTimes(1);
});

test("a page whose data never arrives does not hold the other code back for good", async () => {
  const { preload, showPage } = openPage(60_000);
  showPage();
  await vi.advanceTimersByTimeAsync(6_100);
  expect(preload).toHaveBeenCalledTimes(1);
});

test("leaving the app cancels the wait", async () => {
  const { preload, stop } = openPage(10);
  stop();
  await vi.advanceTimersByTimeAsync(10_000);
  expect(preload).not.toHaveBeenCalled();
});
