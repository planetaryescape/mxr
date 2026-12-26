import { QueryClient } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { setActiveQueryClient } from "@/lib/queryClient";
import { beginOwnChange, useOwnChanges } from "@/state/ownChangeStore";

import { snapshotLists } from "./listSnapshot";

const INBOX = ["mailbox", "inbox"];
const SEARCH = ["search", "launch"];
const qc = new QueryClient();

beforeEach(() => {
  vi.useFakeTimers({ now: 1_000 });
  setActiveQueryClient(qc);
  useOwnChanges.setState({ changes: [] });
});

afterEach(() => {
  qc.clear();
  vi.useRealTimers();
});

function load(key: string[], rows: string[]): void {
  vi.advanceTimersByTime(10);
  qc.setQueryData(key, rows);
}

test("undo puts the list back as it was", async () => {
  load(INBOX, ["a", "b"]);
  const restore = snapshotLists();
  load(INBOX, ["b"]);
  await restore(() => true);
  expect(qc.getQueryData(INBOX)).toEqual(["a", "b"]);
});

test("undo does not bring back an email from a change that the list had not shown yet", async () => {
  load(INBOX, ["a", "b", "c"]);
  vi.advanceTimersByTime(10);
  const first = beginOwnChange({ messageIds: ["a"] });
  vi.advanceTimersByTime(10);
  const whileRunning = snapshotLists();
  first.end();
  const beforeReload = snapshotLists();
  load(INBOX, ["c"]);
  await whileRunning(() => true);
  await beforeReload(() => true);
  expect(qc.getQueryData(INBOX)).toEqual(["c"]);

  const afterReload = snapshotLists();
  load(INBOX, []);
  await afterReload(() => true);
  expect(qc.getQueryData(INBOX)).toEqual(["c"]);
});

test("each list is judged by its own last load", async () => {
  load(INBOX, ["a", "b"]);
  vi.advanceTimersByTime(10);
  beginOwnChange({ messageIds: ["a"] }).end();
  load(SEARCH, ["b"]);
  const restore = snapshotLists();
  load(INBOX, []);
  load(SEARCH, []);
  await restore(() => true);
  expect(qc.getQueryData(INBOX)).toEqual([]);
  expect(qc.getQueryData(SEARCH)).toEqual(["b"]);
});
