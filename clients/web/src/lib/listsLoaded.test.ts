import { QueryClient, QueryObserver } from "@tanstack/react-query";
import { afterEach, expect, test, vi } from "vitest";

import { listsLoaded } from "./listsLoaded";
import { setActiveQueryClient } from "./queryClient";

afterEach(() => vi.useRealTimers());

function heldList() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  setActiveQueryClient(client);
  const answers: ((rows: string[]) => void)[] = [];
  const stop = new QueryObserver(client, {
    queryKey: ["updates"],
    queryFn: () => new Promise<string[]>((resolve) => answers.push(resolve)),
  }).subscribe(() => undefined);
  return { client, answers, stop };
}

test("a reload that a newer one replaced still waits for the newer list", async () => {
  const { client, answers, stop } = heldList();
  answers[0]?.(["first", "second"]);
  await vi.waitFor(() => expect(client.getQueryData(["updates"])).toHaveLength(2));
  let loaded = false;
  const first = client
    .invalidateQueries({ queryKey: ["updates"] })
    .then(() => listsLoaded({ queryKey: ["updates"] }))
    .then(() => (loaded = true));
  await vi.waitFor(() => expect(answers).toHaveLength(2));
  void client.invalidateQueries({ queryKey: ["updates"] });
  await vi.waitFor(() => expect(answers).toHaveLength(3));
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(loaded).toBe(false);
  answers[2]?.(["third"]);
  await first;
  expect(client.getQueryData(["updates"])).toEqual(["third"]);
  stop();
});

test("a list that never arrives is not waited for without end", async () => {
  vi.useFakeTimers();
  const { stop } = heldList();
  let done = false;
  void listsLoaded({ queryKey: ["updates"] }).then(() => (done = true));
  await vi.advanceTimersByTimeAsync(9_000);
  expect(done).toBe(false);
  await vi.advanceTimersByTimeAsync(1_100);
  expect(done).toBe(true);
  stop();
});
