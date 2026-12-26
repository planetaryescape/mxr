import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { awaitJob } from "./mailMutationJobs";

const finished = {
  job: {
    status: "succeeded",
    progress: { completed: 300, total: 300, succeeded: 300, skipped: 0, failed: 0 },
    undo_ids: ["a", "b", "c"],
  },
};

const read = vi.hoisted(() => vi.fn<(path: string) => Promise<typeof finished>>());
vi.mock("@/api/client", async () => (await import("@/test/bridge")).mockBridge(read));

beforeEach(() => {
  vi.useFakeTimers();
  read.mockReset();
});
afterEach(() => vi.useRealTimers());

test("a few lost answers do not end the wait for a job that is still running", async () => {
  read.mockRejectedValueOnce(new Error("busy")).mockRejectedValueOnce(new Error("busy"));
  read.mockResolvedValue(finished);
  const outcome = awaitJob("job-1");
  await vi.advanceTimersByTimeAsync(10_000);
  expect(await outcome).toMatchObject({ ok: true, result: { undo_ids: ["a", "b", "c"] } });
});

test("a daemon that never answers ends the wait with its error", async () => {
  read.mockRejectedValue(new Error("gone"));
  const [outcome] = await Promise.allSettled([
    awaitJob("job-1"),
    vi.advanceTimersByTimeAsync(60_000),
  ]);
  expect(outcome).toMatchObject({ status: "rejected", reason: { message: "gone" } });
});
