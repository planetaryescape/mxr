import { InfiniteQueryObserver, QueryClient, type InfiniteData } from "@tanstack/react-query";
import { type ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { mergeMailboxPages } from "@/features/mailbox/mailboxPages";
import type { MailboxResponse, MessageRowView, MutationResponse } from "@/features/mailbox/types";
import * as placesApi from "@/features/places/api";
import { runSweep } from "@/features/places/sweep";
import { setActiveQueryClient } from "@/lib/queryClient";
import { runLatestUndo, useUndo } from "@/state/undoStore";

import * as mutationJobs from "./mailMutationJobs";
import { rememberBatch, runningBatches } from "./bulkMemory";
import { performMailAction, resumeBulkActions } from "./mailMutations";
import { onMailChangedEvent } from "./mailQueryInvalidation";
import { claimUndo, offerUndo } from "./mailUndo";
import { projectGroups, usePendingMailOps, type LensIdentity } from "./pendingMailOps";

const shownToastId = () => toast.info.mock.calls.at(-1)?.[1]?.id;
const undoneToast = (id: string | number | undefined, description: string) => ({
  id,
  description,
  action: undefined,
});

type Deferred<T> = { promise: Promise<T>; resolve: (value: T) => void; reject: (e: Error) => void };
function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  let reject!: (e: Error) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const api = vi.hoisted(() => ({
  archiveMessages: vi.fn<(ids: string[]) => Promise<MutationResponse>>(),
  starMessages: vi.fn<(ids: string[], starred: boolean) => Promise<MutationResponse>>(),
  fetchSnoozed: vi.fn<() => Promise<{ snoozed: { message_id: string; wake_at: string }[] }>>(
    async () => ({ snoozed: [] }),
  ),
  snoozeMessage:
    vi.fn<(input: { messageId: string; until: string }, expiresAt?: number) => Promise<unknown>>(),
  unsnoozeMessage: vi.fn<(id: string) => Promise<unknown>>(),
  undoMutation: vi.fn<(id: string) => Promise<unknown>>(),
}));

vi.mock("@/features/mailbox/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/features/mailbox/api")>()),
  ...api,
}));

vi.mock("./archiveRecovery", () => ({
  archiveMessagesRecoverably: api.archiveMessages,
  retainedArchive: () => undefined,
}));

interface ToastOptions {
  id?: string | number;
  description?: string;
  action?: { label: ReactNode; onClick: () => void };
}
const toast = vi.hoisted(() => ({
  success: vi.fn<(message: string, options?: ToastOptions) => void>(),
  error: vi.fn<(message: string, options?: ToastOptions) => void>(),
  warning: vi.fn<(message: string, options?: ToastOptions) => void>(),
  info: vi.fn<(message: string, options?: ToastOptions) => void>(),
  loading: vi.fn<(message: string, options?: ToastOptions) => void>(),
  dismiss: vi.fn<(id?: string | number) => void>(),
  getToasts: vi.fn<() => { id: string | number }[]>(() => []),
}));
vi.mock("sonner", () => ({ toast }));

const daemon = vi.hoisted(() => ({ down: false, refused: [] as string[] }));
vi.mock("@/lib/daemonAvailability", () => ({
  isDaemonDown: () => daemon.down,
  refuseWhileDaemonDown: (what: string) => {
    if (daemon.down) daemon.refused.push(what);
    return daemon.down;
  },
}));

const INBOX: LensIdentity = { kind: "inbox" };
const MAILBOX_KEY = ["mailbox", { lens_kind: "inbox", view: "threads" }] as const;
const SEARCH_KEY = ["search", { q: "invoice" }] as const;

function row(id: string, overrides: Partial<MessageRowView> = {}): MessageRowView {
  return {
    id,
    kind: "thread",
    thread_id: `thread-${id}`,
    provider_id: `provider-${id}`,
    sender: "Ada <ada@example.com>",
    subject: `Subject ${id}`,
    snippet: "",
    date: "2026-09-26T10:00:00Z",
    date_label: "",
    date_full: "",
    date_relative: "",
    unread: true,
    starred: false,
    has_attachments: false,
    message_ids: [`${id}-1`, `${id}-2`],
    ...overrides,
  };
}

function page(rows: MessageRowView[]): MailboxResponse {
  return {
    mailbox: {
      lensLabel: "Inbox",
      view: "threads",
      counts: {},
      has_more: false,
      groups: [{ id: "today", label: "Today", rows }],
    },
  };
}

function ok(requested: number, mutationId?: string): MutationResponse {
  return {
    ok: true,
    result: { requested, succeeded: requested, skipped: 0, failed: 0, mutation_id: mutationId },
  };
}

async function performAndHearBack(...args: Parameters<typeof performMailAction>) {
  const done = performMailAction(...args);
  await vi.advanceTimersByTimeAsync(0);
  onMailChangedEvent(qc);
  await vi.advanceTimersByTimeAsync(0);
  return done;
}

let qc: QueryClient;
let refetch: ReturnType<typeof vi.fn<() => Promise<MailboxResponse>>>;
let unsubscribe: () => void;

function renderedInbox() {
  const data = qc.getQueryData<InfiniteData<MailboxResponse>>(MAILBOX_KEY);
  const merged = mergeMailboxPages(data?.pages ?? [], "threads");
  const groups = projectGroups(
    merged?.mailbox.groups ?? [],
    usePendingMailOps.getState().ops,
    INBOX,
  );
  return groups.flatMap((group) => group.rows);
}

beforeEach(() => {
  qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  setActiveQueryClient(qc);
  usePendingMailOps.setState({ ops: [] });
  useUndo.getState().clear();
  qc.setQueryData<InfiniteData<MailboxResponse>>(MAILBOX_KEY, {
    pages: [page([row("a"), row("b")])],
    pageParams: [0],
  });
  qc.setQueryData(SEARCH_KEY, { groups: [] });
  refetch = vi.fn<() => Promise<MailboxResponse>>(async () => page([row("a"), row("b")]));
  const observer = new InfiniteQueryObserver(qc, {
    queryKey: MAILBOX_KEY,
    queryFn: () => refetch(),
    initialPageParam: 0,
    getNextPageParam: () => undefined,
    staleTime: Infinity,
  });
  unsubscribe = observer.subscribe(() => undefined);
});

afterEach(() => {
  vi.useRealTimers();
  daemon.down = false;
  daemon.refused = [];
  unsubscribe();
  qc.clear();
  vi.clearAllMocks();
  vi.restoreAllMocks();
});

describe("performMailAction", () => {
  test("Archive takes the row out at once, while the daemon reviews and runs it", async () => {
    const request = deferred<MutationResponse>();
    api.archiveMessages.mockReturnValue(request.promise);

    const done = performMailAction("archive", ["a-1", "a-2"]);

    expect(renderedInbox().map((item) => item.id)).toEqual(["b"]);
    request.resolve(ok(2));
    await done;
  });

  test("a second Archive of a message already in flight starts nothing and keeps the u slot", async () => {
    const request = deferred<MutationResponse>();
    api.archiveMessages.mockReturnValue(request.promise);

    const first = performMailAction("archive", ["a-1", "a-2"]);
    const undoSlot = useUndo.getState().lastUndo;
    await expect(performMailAction("archive", ["a-1"])).resolves.toEqual({ ok: false });

    expect(api.archiveMessages).toHaveBeenCalledTimes(1);
    expect(useUndo.getState().lastUndo).toBe(undoSlot);
    request.resolve(ok(2, "mut-1"));
    await first;

    api.archiveMessages.mockResolvedValue(ok(1, "mut-2"));
    await expect(performMailAction("archive", ["a-1"])).resolves.toMatchObject({ ok: true });
    expect(api.archiveMessages).toHaveBeenCalledTimes(2);
  });

  test("a failure brings back only its own rows while a later op stays pending", async () => {
    const archive = deferred<MutationResponse>();
    const star = deferred<MutationResponse>();
    api.archiveMessages.mockReturnValue(archive.promise);
    api.starMessages.mockReturnValue(star.promise);

    const first = performMailAction("archive", ["a-1", "a-2"]);
    const second = performMailAction("star", ["b-1", "b-2"]);
    expect(renderedInbox().map(({ id, starred }) => ({ id, starred }))).toEqual([
      { id: "b", starred: true },
    ]);

    archive.reject(new Error("daemon offline"));
    await expect(first).resolves.toMatchObject({ ok: false });

    expect(toast.error).toHaveBeenCalledWith(
      "Couldn't archive 2 messages",
      expect.objectContaining({ description: "daemon offline" }),
    );
    expect(usePendingMailOps.getState().ops.map((item) => item.action)).toEqual(["star"]);
    expect(renderedInbox().map(({ id, starred }) => ({ id, starred }))).toEqual([
      { id: "a", starred: false },
      { id: "b", starred: true },
    ]);

    star.resolve(ok(2));
    await second;
    expect(usePendingMailOps.getState().ops).toEqual([]);
  });

  test("partial success is a failure that says how many changed", async () => {
    api.archiveMessages.mockResolvedValue({
      ok: true,
      result: {
        requested: 3,
        succeeded: 2,
        skipped: 0,
        failed: 1,
        accounts: [
          {
            account_id: "acc-1",
            account_name: "Work",
            succeeded: 2,
            skipped: 0,
            failed: 1,
            error: "rate limited",
          },
        ],
      },
    });

    const outcome = await performMailAction("archive", ["a-1", "a-2", "b-1"]);

    expect(outcome.ok).toBe(false);
    expect(outcome.response?.result?.succeeded).toBe(2);
    expect(toast.success).not.toHaveBeenCalled();
    expect(toast.error).not.toHaveBeenCalled();
    expect(toast.warning).toHaveBeenCalledWith(
      "Archived 2 of 3 messages; the rest failed",
      expect.objectContaining({
        description: "1 message did not change. Work: rate limited",
      }),
    );
    expect(usePendingMailOps.getState().ops).toEqual([]);
    expect(useUndo.getState().lastUndo).toBeNull();
  });

  test("a partial archive counts only emails that were in the inbox", async () => {
    api.archiveMessages.mockResolvedValue({
      ok: true,
      result: { requested: 5, succeeded: 4, unchanged: 2, skipped: 0, failed: 1 },
    });

    await performMailAction("archive", ["a", "b", "c", "d", "e"]);

    expect(toast.warning).toHaveBeenCalledWith(
      "Archived 2 of 3 messages; the rest failed",
      expect.objectContaining({ description: "1 message did not change." }),
    );
  });

  test("a large batch that fails partway says in one toast how many did and did not change", async () => {
    const ids = Array.from({ length: 400 }, (_, index) => `m-${index}`);
    vi.spyOn(mutationJobs, "runAsJob").mockResolvedValue({
      ok: false,
      result: {
        requested: 400,
        succeeded: 250,
        skipped: 0,
        failed: 150,
        undo_ids: ["job-a", "job-b"],
      },
    });
    api.undoMutation.mockResolvedValue({});

    await performMailAction("trash", ids);

    expect(toast.success).not.toHaveBeenCalled();
    expect(toast.warning).toHaveBeenCalledExactlyOnceWith(
      expect.stringContaining("250 of 400 messages"),
      expect.objectContaining({
        description: "150 messages did not change. Press u to undo what changed.",
      }),
    );
    runLatestUndo();
    await vi.waitFor(() =>
      expect(toast.success).toHaveBeenCalledExactlyOnceWith(
        "Undone",
        expect.objectContaining({ description: "Moved 250 messages to Trash" }),
      ),
    );
    expect(api.undoMutation.mock.calls.map(([id]) => id)).toEqual(["job-b", "job-a"]);
  });

  test("Undo after a large batch reverses every part of it", async () => {
    const ids = Array.from({ length: 400 }, (_, index) => `m-${index}`);
    vi.spyOn(mutationJobs, "runAsJob").mockResolvedValue({
      ok: true,
      result: {
        requested: 400,
        succeeded: 400,
        skipped: 0,
        failed: 0,
        undo_ids: ["job-a", "job-b", "job-c"],
      },
    });
    api.undoMutation.mockResolvedValue({});

    await performMailAction("read", ids);
    expect(toast.warning).not.toHaveBeenCalled();
    runLatestUndo();

    await vi.waitFor(() =>
      expect(toast.success).toHaveBeenCalledExactlyOnceWith(
        "Undone",
        undoneToast(shownToastId(), "Marked 400 messages as read"),
      ),
    );
    expect(api.undoMutation.mock.calls.map(([id]) => id)).toEqual(["job-c", "job-b", "job-a"]);
  });

  test("a page that reloads during a large batch picks it up again, with its undo", async () => {
    const ids = Array.from({ length: 140 }, (_, index) => `m-${index}`);
    const running = deferred<MutationResponse>();
    rememberBatch({
      id: "op-before-reload",
      action: "trash",
      ids,
      startedAt: Date.now(),
      work: { kind: "job", id: "job-9" },
    });
    const awaited = vi.spyOn(mutationJobs, "awaitJob").mockReturnValue(running.promise);
    api.undoMutation.mockResolvedValue({});

    resumeBulkActions();
    expect(awaited).toHaveBeenCalledExactlyOnceWith("job-9", expect.any(Function));
    expect(usePendingMailOps.getState().ops).toMatchObject([
      { action: "trash", messageIds: new Set(ids) },
    ]);
    expect(runningBatches()).toHaveLength(1);

    running.resolve({
      ok: true,
      result: { requested: 140, succeeded: 140, skipped: 0, failed: 0, undo_ids: ["job-a"] },
    });
    await vi.waitFor(() => expect(runningBatches()).toEqual([]));
    runLatestUndo();
    await vi.waitFor(() => expect(api.undoMutation).toHaveBeenCalledOnce());
  });

  test("a large batch is remembered only while it runs", async () => {
    const ids = Array.from({ length: 140 }, (_, index) => `n-${index}`);
    const running = deferred<MutationResponse>();
    vi.spyOn(mutationJobs, "runAsJob").mockImplementation((_command, _report, onStarted) => {
      onStarted?.("job-1");
      return running.promise;
    });
    const done = performMailAction("trash", ids);
    expect(runningBatches()).toMatchObject([
      { action: "trash", work: { kind: "job", id: "job-1" } },
    ]);
    running.reject(new Error("rate limited"));
    await done;
    expect(runningBatches()).toEqual([]);
  });

  test("undoing a batch of snoozes answers at once", async () => {
    const ids = Array.from({ length: 60 }, (_, index) => `z-${index}`);
    api.snoozeMessage.mockResolvedValue({ ok: true });
    api.snoozeMessage.mockRejectedValueOnce(new Error("busy"));
    api.unsnoozeMessage.mockReturnValue(new Promise(() => undefined));
    await performMailAction("snooze", ids, { until: "2026-12-26T09:00:00Z" });
    toast.loading.mockClear();
    runLatestUndo();
    await vi.waitFor(() =>
      expect(toast.loading).toHaveBeenCalledWith("Undoing…", expect.anything()),
    );
  });

  test("while the daemon is down nothing moves, nothing is sent, and it says why", async () => {
    daemon.down = true;
    const outcome = await performMailAction("archive", ["a-1", "a-2"]);
    expect(outcome.ok).toBe(false);
    expect(daemon.refused).toEqual(["archive"]);
    expect(api.archiveMessages).not.toHaveBeenCalled();
    expect(usePendingMailOps.getState().ops).toEqual([]);
    expect(renderedInbox().map((r) => r.id)).toEqual(["a", "b"]);
    expect(useUndo.getState().lastUndo).toBeNull();
  });
});

describe("undo", () => {
  test.each(["keyboard", "toast"])(
    "expired Undo from the %s leaves the archive in place",
    async (source) => {
      vi.useFakeTimers();
      api.archiveMessages.mockResolvedValue(ok(2, "mut-expired"));
      api.undoMutation.mockResolvedValue({ ok: true });
      refetch.mockResolvedValue(page([row("b")]));
      await performAndHearBack("archive", ["a-1", "a-2"]);
      expect(renderedInbox().map((item) => item.id)).toEqual(["b"]);

      const restored = vi.spyOn(qc, "setQueryData");
      await vi.advanceTimersByTimeAsync(60_000);
      if (source === "keyboard") runLatestUndo();
      else toast.info.mock.calls.at(-1)?.[1]?.action?.onClick();
      await vi.advanceTimersByTimeAsync(0);

      expect(useUndo.getState().lastUndo).toBeNull();
      expect(restored).not.toHaveBeenCalled();
      expect(api.undoMutation).not.toHaveBeenCalled();
      expect(renderedInbox().map((item) => item.id)).toEqual(["b"]);
    },
  );

  test("Undo cannot restore the list if query cancellation runs past the deadline", async () => {
    vi.useFakeTimers();
    api.archiveMessages.mockResolvedValue(ok(2, "mut-delayed"));
    api.undoMutation.mockResolvedValue({ ok: true });
    refetch.mockResolvedValue(page([row("b")]));
    await performAndHearBack("archive", ["a-1", "a-2"]);

    refetch.mockClear();
    const cancellation = deferred<void>();
    vi.spyOn(qc, "cancelQueries").mockReturnValueOnce(cancellation.promise);
    const restored = vi.spyOn(qc, "setQueryData");
    await vi.advanceTimersByTimeAsync(59_999);
    const undo = useUndo.getState().lastUndo!();
    await vi.advanceTimersByTimeAsync(1);
    cancellation.resolve(undefined);

    await expect(undo).resolves.toBe(false);
    expect(refetch).toHaveBeenCalledTimes(1);
    expect(restored).not.toHaveBeenCalled();
    expect(api.undoMutation).not.toHaveBeenCalled();
  });

  test("an Undo offer expires even when the caller supplies no deadline", async () => {
    vi.useFakeTimers();
    const reverse = vi.fn<() => Promise<boolean>>(async () => true);
    const claim = claimUndo();
    const undo = offerUndo("archive", "Archived", "test-undo", reverse, claim.run);
    claim.settle(undo);

    await vi.advanceTimersByTimeAsync(60_000);

    expect(runLatestUndo()).toBeNull();
    await expect(undo?.()).resolves.toBe(false);
    expect(reverse).not.toHaveBeenCalled();
  });

  test("a snooze that fails for one message can be undone for the others", async () => {
    api.snoozeMessage.mockImplementation(async ({ messageId }) => {
      if (messageId === "a-2") throw new Error("refused");
      return { ok: true };
    });
    api.unsnoozeMessage.mockResolvedValue({ ok: true });
    const outcome = await performMailAction("snooze", ["a-1", "a-2", "a-3"], {
      until: "2027-01-01T00:00:00Z",
    });
    expect(outcome.ok).toBe(false);

    expect(runLatestUndo()).toBe("mail");
    await vi.waitFor(() => expect(api.unsnoozeMessage).toHaveBeenCalledTimes(2));
    expect(api.unsnoozeMessage.mock.calls.map(([id]) => id)).toEqual(["a-1", "a-3"]);
  });

  test("u tries again for the messages that did not come back", async () => {
    api.snoozeMessage.mockResolvedValue({ ok: true });
    api.unsnoozeMessage.mockResolvedValue({ ok: true });
    api.unsnoozeMessage.mockRejectedValueOnce(new Error("busy"));
    await performMailAction("snooze", ["a-1", "a-2"], { until: "2027-01-01T00:00:00Z" });

    runLatestUndo();
    await vi.waitFor(() =>
      expect(toast.error).toHaveBeenCalledWith(
        "Some messages weren't restored",
        expect.objectContaining({ description: "1 message of 2 is still snoozed." }),
      ),
    );
    api.unsnoozeMessage.mockClear();
    expect(runLatestUndo()).toBe("mail");
    await vi.waitFor(() =>
      expect(api.unsnoozeMessage.mock.calls.map(([id]) => id)).toEqual(["a-1"]),
    );
  });

  test("undoing a new wake time brings the first one back and does not wake the message", async () => {
    const first = "2026-12-28T09:00:00Z";
    api.fetchSnoozed.mockResolvedValueOnce({ snoozed: [{ message_id: "a-1", wake_at: first }] });
    api.snoozeMessage.mockResolvedValue({ ok: true });
    api.unsnoozeMessage.mockResolvedValue({ ok: true });
    await performMailAction("snooze", ["a-1", "a-2"], { until: "2027-01-01T00:00:00Z" });
    api.snoozeMessage.mockClear();

    expect(runLatestUndo()).toBe("mail");
    await vi.waitFor(() =>
      expect(api.snoozeMessage).toHaveBeenCalledExactlyOnceWith(
        { messageId: "a-1", until: first },
        expect.any(Number),
      ),
    );
    expect(api.unsnoozeMessage.mock.calls.map(([id]) => id)).toEqual(["a-2"]);
  });

  test("expired snooze Undo cannot wake a message", async () => {
    vi.useFakeTimers();
    api.snoozeMessage.mockResolvedValue({ ok: true });
    api.unsnoozeMessage.mockResolvedValue({ ok: true });
    await performAndHearBack("snooze", ["a-1"], { until: "2027-01-01T00:00:00Z" });
    const undo = useUndo.getState().lastUndo;

    await vi.advanceTimersByTimeAsync(60_000);

    await expect(undo?.()).resolves.toBe(false);
    expect(api.unsnoozeMessage).not.toHaveBeenCalled();
  });

  test("a stopped sweep cannot start Undo after the browser deadline", async () => {
    vi.useFakeTimers();
    const preview: placesApi.SweepPreview = {
      place: "paper_trail",
      count: 2,
      pinned_excluded: 0,
      preview_token: "preview",
      sample_subjects: [],
      senders: [],
    };
    vi.spyOn(placesApi, "commitSweep").mockResolvedValue({
      kind: "PlaceSwept",
      dry_run: false,
      preview,
      job: {
        job_id: "sweep",
        kind: "mutation",
        started_at: Date.now(),
        status: "queued",
        progress: { total: 2, completed: 0, succeeded: 0, skipped: 0, failed: 0 },
      },
    });
    vi.spyOn(mutationJobs, "awaitJob").mockResolvedValue({
      ok: false,
      result: { requested: 2, succeeded: 1, failed: 1, skipped: 0, undo_ids: ["sweep-undo"] },
    });
    api.undoMutation.mockResolvedValue({ ok: true });
    await expect(
      runSweep({ accountId: "account", senderEmail: "ada@example.com" }, preview, "Ada"),
    ).resolves.toBe(false);
    const action = toast.error.mock.calls[0]?.[1]?.action;
    expect(action?.label).toBe("Undo");
    expect(useUndo.getState().lastUndo).toBeNull();

    await vi.advanceTimersByTimeAsync(60_000);
    action?.onClick();

    expect(api.undoMutation).not.toHaveBeenCalled();
  });

  test("Retry stays open for a minute after the undo that partly failed, then lapses", async () => {
    vi.useFakeTimers();
    api.archiveMessages.mockResolvedValue(ok(2, "mut-retry"));
    api.undoMutation.mockRejectedValueOnce(new Error("can be retried with the same undo"));
    refetch.mockResolvedValue(page([row("b")]));
    await performAndHearBack("archive", ["a-1", "a-2"]);
    await vi.advanceTimersByTimeAsync(59_000);
    await expect(useUndo.getState().lastUndo!()).resolves.toBe(false);
    const retry = toast.error.mock.calls[0]?.[1]?.action;
    if (!retry) throw new Error("Undo did not offer a retry");

    api.undoMutation.mockRejectedValueOnce(new Error("can be retried with the same undo"));
    await vi.advanceTimersByTimeAsync(30_000);
    retry.onClick();
    await vi.advanceTimersByTimeAsync(0);
    expect(api.undoMutation).toHaveBeenCalledTimes(2);

    const lastRetry = toast.error.mock.calls[1]?.[1]?.action;
    await vi.advanceTimersByTimeAsync(60_000);
    lastRetry?.onClick();
    await vi.advanceTimersByTimeAsync(0);
    expect(api.undoMutation).toHaveBeenCalledTimes(2);
    expect(useUndo.getState().lastUndo).toBeNull();
  });

  test("the toast names the item at once, and the same toast becomes the answer", async () => {
    const answer = deferred<MutationResponse>();
    api.archiveMessages.mockReturnValue(answer.promise);
    const pending = performMailAction("archive", ["a-1"], { name: "Contract renewal, Samir" });
    expect(toast.info).toHaveBeenCalledTimes(1);
    expect(toast.info.mock.calls[0]?.[0]).toBe("Archived: Contract renewal, Samir");
    answer.resolve(ok(1, "mut-named"));
    await pending;
    expect(toast.info).toHaveBeenCalledTimes(2);
    const ids = toast.info.mock.calls.map(([, options]) => options?.id);
    expect(new Set(ids).size).toBe(1);
  });

  test("a late answer does not bring back the toast of an earlier change", async () => {
    const first = deferred<MutationResponse>();
    api.archiveMessages.mockReturnValueOnce(first.promise);
    api.archiveMessages.mockResolvedValueOnce(ok(1, "mut-second"));
    api.undoMutation.mockResolvedValue({});
    const early = performMailAction("archive", ["a-1"], { name: "First, Samir" });
    const late = performMailAction("archive", ["a-2"], { name: "Second, Ada" });
    first.resolve(ok(1, "mut-first"));
    await Promise.all([early, late]);
    expect(toast.info.mock.calls.map(([title]) => title)).toEqual([
      "Archived: First, Samir",
      "Archived: Second, Ada",
      "Archived: Second, Ada",
    ]);

    runLatestUndo();
    await vi.waitFor(() => expect(api.undoMutation).toHaveBeenCalledTimes(1));
    runLatestUndo();
    await vi.waitFor(() => expect(api.undoMutation).toHaveBeenCalledTimes(2));
    expect(api.undoMutation.mock.calls.map(([id]) => id)).toEqual(["mut-second", "mut-first"]);
  });

  test("a refused change turns the toast that announced it into the refusal", async () => {
    api.archiveMessages.mockImplementation(async () => {
      toast.getToasts.mockReturnValue([{ id: toast.info.mock.calls[0]?.[1]?.id ?? "" }]);
      throw new Error("the mail server refused");
    });
    await performMailAction("archive", ["a-1"], { name: "Contract renewal, Samir" });
    const announced = toast.info.mock.calls[0]?.[1]?.id;
    expect(announced).toBeDefined();
    expect(toast.dismiss).not.toHaveBeenCalled();
    expect(toast.error).toHaveBeenCalledExactlyOnceWith(
      "Couldn't archive Contract renewal, Samir",
      expect.objectContaining({ id: announced }),
    );
  });

  test("a refusal whose announcement already left gets its own toast", async () => {
    api.archiveMessages.mockRejectedValue(new Error("the mail server refused"));
    toast.getToasts.mockReturnValue([]);
    await performMailAction("archive", ["a-1"], { name: "Contract renewal, Samir" });
    expect(toast.error).toHaveBeenCalledExactlyOnceWith(
      "Couldn't archive Contract renewal, Samir",
      expect.objectContaining({ id: undefined }),
    );
  });

  test.each([
    [5, 4, "Archived 1 message. 4 already archived"],
    [3, 3, "Already archived: 3 messages"],
  ])("Archive of %i messages says that %i were already archived", async (all, unchanged, says) => {
    api.archiveMessages.mockResolvedValue({
      ok: true,
      result: { requested: all, succeeded: all, unchanged, skipped: 0, failed: 0 },
    });
    await performMailAction(
      "archive",
      Array.from({ length: all }, (_, index) => `m-${index}`),
    );
    expect(toast.info).toHaveBeenCalledWith(says, expect.anything());
  });

  test("a named archive keeps its name when one part was already archived", async () => {
    api.archiveMessages.mockResolvedValue({
      ok: true,
      result: { requested: 2, succeeded: 2, unchanged: 1, skipped: 0, failed: 0 },
    });
    await performMailAction("archive", ["m-1", "m-2"], { name: "Pricing copy, Ruth" });
    expect(toast.info).toHaveBeenCalledWith(
      "Archived: Pricing copy, Ruth. 1 already archived",
      expect.anything(),
    );
  });

  test("Undo from the toast reverses the mutation and refreshes search results too", async () => {
    api.archiveMessages.mockResolvedValue(ok(2, "mut-9"));
    api.undoMutation.mockResolvedValue({ ok: true });
    await performMailAction("archive", ["a-1", "a-2"]);
    expect(qc.getQueryState(SEARCH_KEY)?.isInvalidated).toBe(true);
    qc.setQueryData(SEARCH_KEY, { groups: [] });
    expect(qc.getQueryState(SEARCH_KEY)?.isInvalidated).toBe(false);

    const [, options] = toast.info.mock.calls.at(-1)!;
    options?.action?.onClick();

    await vi.waitFor(() =>
      expect(toast.success).toHaveBeenCalledWith(
        "Undone",
        undoneToast(shownToastId(), "Archived 2 messages"),
      ),
    );
    expect(api.undoMutation).toHaveBeenCalledWith("mut-9", expect.any(Number), expect.any(Number));
    await vi.waitFor(() => expect(qc.getQueryState(SEARCH_KEY)?.isInvalidated).toBe(true));
    expect(useUndo.getState().lastMutationId).toBeNull();
  });

  test("undo puts the row back before the daemon answers", async () => {
    const undone = deferred<{ ok: boolean }>();
    api.archiveMessages.mockResolvedValue(ok(2, "mut-back"));
    api.undoMutation.mockReturnValue(undone.promise);
    refetch.mockResolvedValueOnce(page([row("b")]));
    await performMailAction("archive", ["a-1", "a-2"]);
    await vi.waitFor(() => expect(renderedInbox().map((item) => item.id)).toEqual(["b"]));

    const back = useUndo.getState().lastUndo!();
    await vi.waitFor(() => expect(renderedInbox().map((item) => item.id)).toEqual(["a", "b"]));

    undone.resolve({ ok: true });
    await expect(back).resolves.toBe(true);
  });

  test("Archive on an email whose undo still runs waits for that undo", async () => {
    const undone = deferred<{ ok: boolean }>();
    api.archiveMessages.mockResolvedValue(ok(1, "mut-again"));
    api.undoMutation.mockReturnValueOnce(undone.promise);
    await performMailAction("archive", ["a-1"]);
    const back = useUndo.getState().lastUndo!();
    await vi.waitFor(() => expect(api.undoMutation).toHaveBeenCalledOnce());

    const again = performMailAction("archive", ["a-1"]);
    const other = performMailAction("star", ["b-1"]);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(api.archiveMessages).toHaveBeenCalledOnce();

    undone.resolve({ ok: true });
    await back;
    expect(await again).toMatchObject({ ok: true });
    expect(api.archiveMessages).toHaveBeenCalledTimes(2);
    await other;
  });

  test("the last change to an email wins when an earlier one waits for an undo", async () => {
    const undone = deferred<{ ok: boolean }>();
    api.archiveMessages.mockResolvedValue(ok(1, "mut-b"));
    api.starMessages.mockImplementation(async (ids) => ok(ids.length));
    api.undoMutation.mockReturnValueOnce(undone.promise);
    await performMailAction("archive", ["b-1"]);
    const back = useUndo.getState().lastUndo!();
    await vi.waitFor(() => expect(api.undoMutation).toHaveBeenCalledOnce());

    const star = performMailAction("star", ["a-1", "b-1"]);
    const unstar = performMailAction("unstar", ["a-1"]);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(api.starMessages).not.toHaveBeenCalled();

    undone.resolve({ ok: true });
    await Promise.all([back, star, unstar]);
    expect(api.starMessages.mock.calls.map(([ids, starred]) => [ids, starred])).toEqual([
      [["a-1", "b-1"], true],
      [["a-1"], false],
    ]);
  });

  test("u still waits for the daemon when Archive has been pending for over a minute", async () => {
    vi.setSystemTime(new Date());
    const answer = deferred<MutationResponse>();
    api.archiveMessages.mockReturnValue(answer.promise);
    api.undoMutation.mockResolvedValue({ ok: true });
    refetch.mockImplementation(async () =>
      page(api.undoMutation.mock.calls.length > 0 ? [row("a"), row("b")] : [row("b")]),
    );

    const done = performMailAction("archive", ["a-1"]);
    vi.setSystemTime(Date.now() + 61_000);
    const early = useUndo.getState().lastUndo;
    expect(early).toBeTypeOf("function");
    expect(runLatestUndo()).toBe("mail");

    answer.resolve(ok(1, "mut-early"));
    await vi.waitFor(() =>
      expect(api.undoMutation).toHaveBeenCalledWith(
        "mut-early",
        expect.any(Number),
        expect.any(Number),
      ),
    );
    await done;
    await vi.waitFor(() =>
      expect(toast.success).toHaveBeenCalledWith(
        "Undone",
        undoneToast(shownToastId(), "Archived 1 message"),
      ),
    );
    expect(renderedInbox().map((item) => item.id)).toEqual(["a", "b"]);
    expect(useUndo.getState().lastUndo).toBeNull();
  });

  test("the toast keeps the archive undo available while the daemon is down", async () => {
    vi.setSystemTime(new Date());
    api.archiveMessages.mockResolvedValue(ok(2, "mut-offline"));
    api.undoMutation.mockResolvedValue({ ok: true });
    refetch.mockResolvedValueOnce(page([row("b")]));
    await performMailAction("archive", ["a-1", "a-2"]);
    expect(renderedInbox().map((item) => item.id)).toEqual(["b"]);
    const action = toast.info.mock.calls.at(-1)?.[1]?.action;
    const undo = useUndo.getState().lastUndo;
    if (!action) throw new Error("Archive did not offer an Undo action");
    expect(undo).toBeTypeOf("function");

    daemon.down = true;
    action.onClick();
    expect(daemon.refused).toEqual(["undo"]);
    expect(api.undoMutation).not.toHaveBeenCalled();
    expect(useUndo.getState().lastUndo).toBe(undo);
    expect(renderedInbox().map((item) => item.id)).toEqual(["b"]);

    daemon.down = false;
    vi.setSystemTime(Date.now() + 59_999);
    expect(runLatestUndo()).toBe("mail");
    await vi.waitFor(() =>
      expect(toast.success).toHaveBeenCalledWith(
        "Undone",
        undoneToast(shownToastId(), "Archived 2 messages"),
      ),
    );
    expect(api.undoMutation).toHaveBeenCalledExactlyOnceWith(
      "mut-offline",
      expect.any(Number),
      expect.any(Number),
    );
    expect(renderedInbox().map((item) => item.id)).toEqual(["a", "b"]);
    expect(useUndo.getState().lastUndo).toBeNull();
  });

  test("snooze Undo warns when earlier snooze times could not be read", async () => {
    api.fetchSnoozed.mockRejectedValueOnce(new Error("timeout"));
    api.snoozeMessage.mockResolvedValue({ ok: true });
    api.unsnoozeMessage.mockResolvedValue({ ok: true });

    await performMailAction("snooze", ["a-1"], { until: "2027-01-01T00:00:00Z" });
    toast.info.mockClear();

    expect(runLatestUndo()).toBe("mail");
    await vi.waitFor(() =>
      expect(toast.info).toHaveBeenCalledWith(
        "Returned to Inbox",
        expect.objectContaining({
          description:
            "The email returned to Inbox because the earlier snooze time could not be restored.",
        }),
      ),
    );
  });

  test("partial snooze of 3 of 4 conversations names 3 conversations on Undo", async () => {
    api.snoozeMessage.mockImplementation(async ({ messageId }) => {
      if (messageId === "c4") throw new Error("refused");
      return { ok: true };
    });
    api.unsnoozeMessage.mockResolvedValue({ ok: true });

    await performMailAction("snooze", ["c1", "c2", "c3", "c4"], {
      until: "2027-01-01T00:00:00Z",
      payload: { untilLabel: "Tomorrow" },
      conversations: [["c1"], ["c2"], ["c3"], ["c4"]],
    });

    expect(toast.warning).toHaveBeenCalledWith(
      "Snoozed 3 of 4 conversations; the rest failed",
      expect.objectContaining({
        id: expect.any(String),
        description: expect.stringContaining("Press u to undo what changed."),
      }),
    );
    const warningId = toast.warning.mock.calls.at(-1)?.[1]?.id;

    expect(runLatestUndo()).toBe("mail");
    await vi.waitFor(() =>
      expect(toast.success).toHaveBeenCalledWith(
        "Undone",
        undoneToast(warningId, "Snoozed 3 conversations until Tomorrow"),
      ),
    );
  });

  test("archiving 29 messages in 27 conversations states both counts clearly on Undo", async () => {
    const conversations = [
      ["m-1", "m-2"],
      ["m-3", "m-4"],
      ...Array.from({ length: 25 }, (_, index) => [`m-${index + 5}`]),
    ];
    const allIds = conversations.flat();
    api.archiveMessages.mockResolvedValueOnce({
      ok: true,
      changedIds: allIds,
      result: {
        requested: 29,
        succeeded: 29,
        unchanged: 0,
        skipped: 0,
        failed: 0,
        mutation_id: "mut-29-27",
      },
    });
    api.undoMutation.mockResolvedValue({ ok: true });

    await performMailAction("archive", allIds, { conversations });
    expect(toast.info).toHaveBeenCalledWith(
      "Archived 29 messages in 27 conversations",
      expect.anything(),
    );

    expect(runLatestUndo()).toBe("mail");
    await vi.waitFor(() =>
      expect(toast.success).toHaveBeenCalledWith(
        "Undone",
        undoneToast(shownToastId(), "Archived 29 messages in 27 conversations"),
      ),
    );
  });

  test("a late answer to an earlier star does not overwrite an active send countdown", async () => {
    const star = deferred<MutationResponse>();
    api.starMessages.mockReturnValueOnce(star.promise);

    const pendingStar = performMailAction("star", ["a-1"], { name: "Budget, Ada" });
    expect(toast.info).toHaveBeenCalledTimes(1);

    const cancelSend = vi.fn<() => void>();
    useUndo.getState().addPendingSend(cancelSend, Date.now() + 10);

    star.resolve(ok(1, "mut-late-star"));
    await pendingStar;

    expect(toast.info).toHaveBeenCalledTimes(1);
    expect(runLatestUndo()).toBe("send");
    expect(cancelSend).toHaveBeenCalledOnce();
  });
});
