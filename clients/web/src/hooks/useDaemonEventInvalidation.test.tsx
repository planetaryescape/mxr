/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider, useQuery } from "@tanstack/react-query";
import { render } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import type { DaemonEvent, DaemonEventHandler } from "@/api/events";
import { useConnectionStore } from "@/state/connectionStore";

import { useDaemonEventInvalidation } from "./useDaemonEventInvalidation";

const events = vi.hoisted(() => ({ handler: undefined as DaemonEventHandler | undefined }));
vi.mock("@/hooks/useDaemonEvents", () => ({
  useDaemonEvents: (handler: DaemonEventHandler) => {
    events.handler = handler;
  },
}));

const live = vi.hoisted(() => ({
  listeners: new Set<(status: { state: string }) => void>(),
}));
vi.mock("@/lib/ws", () => ({
  daemonEvents: {
    onStatus: (listener: (status: { state: string }) => void) => {
      live.listeners.add(listener);
      listener({ state: "connecting" });
      return () => live.listeners.delete(listener);
    },
  },
}));

const toastMock = vi.hoisted(() => ({
  error: vi.fn<typeof import("sonner").toast.error>(),
  info: vi.fn<typeof import("sonner").toast.info>(),
  success: vi.fn<typeof import("sonner").toast.success>(),
}));
vi.mock("sonner", () => ({ toast: toastMock }));

function Harness(): null {
  useDaemonEventInvalidation();
  return null;
}

function setup() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const invalidate = vi.spyOn(queryClient, "invalidateQueries").mockResolvedValue();
  const wrapper = (children: ReactNode) => (
    <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
  );
  render(wrapper(<Harness />));
  const emit = (event: DaemonEvent) => events.handler?.(event);
  const mailKeys = [["mailbox"], ["thread"], ["search"], ["reply-queue"], ["shell"], ["settings"]];
  const invalidatedKeys = () =>
    invalidate.mock.calls.flatMap((call) => {
      const filters = call[0];
      if (filters?.queryKey) return [JSON.stringify(filters.queryKey)];
      if (filters?.predicate) {
        return mailKeys
          .filter((queryKey) => filters.predicate?.({ queryKey } as never))
          .map((queryKey) => JSON.stringify(queryKey));
      }
      return [];
    });
  const invalidates = (queryKey: unknown[], meta?: Record<string, unknown>) =>
    invalidate.mock.calls.some(
      ([filters]) =>
        filters === undefined || filters.predicate?.({ queryKey, meta } as never) === true,
    );
  return { emit, invalidatedKeys, invalidates };
}

describe("useDaemonEventInvalidation", () => {
  test("asks once more after answers that came before the live connection", async () => {
    vi.useFakeTimers();
    window.mxrFirstReads = new Map();
    const { invalidates } = setup();
    const connect = () => live.listeners.forEach((listener) => listener({ state: "connected" }));
    expect(invalidates(["mailbox"])).toBe(false);
    connect();
    await vi.advanceTimersByTimeAsync(5_000);
    expect(invalidates(["mailbox"])).toBe(true);
    expect(window.mxrFirstReads).toBeUndefined();
    vi.useRealTimers();
  });

  test("does not ask again when no answer came early", async () => {
    vi.useFakeTimers();
    const { invalidates } = setup();
    live.listeners.forEach((listener) => listener({ state: "connected" }));
    await vi.advanceTimersByTimeAsync(5_000);
    expect(invalidates(["mailbox"])).toBe(false);
    vi.useRealTimers();
  });

  beforeEach(() => {
    events.handler = undefined;
    toastMock.error.mockClear();
    useConnectionStore.setState({
      state: "offline",
      errorMessage: undefined,
      lastErrorAt: undefined,
    });
  });
  afterEach(() => {
    vi.clearAllMocks();
  });

  test("counted contacts bring the history to Messages", () => {
    const { emit, invalidatedKeys } = setup();
    emit({ type: "ContactsRefreshed" });
    expect(invalidatedKeys()).toContain(JSON.stringify(["messages-mode"]));
  });

  test("placed mail refreshes the parcels, which the daemon scans first", () => {
    vi.useFakeTimers();
    try {
      const { emit, invalidates } = setup();
      emit({ type: "ModesChanged", account_id: "synthetic" });
      vi.runAllTimers();
      expect(invalidates(["deliveries"])).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });

  test("mail changed by another client refreshes the lists and counts", () => {
    vi.useFakeTimers();
    try {
      const { emit, invalidatedKeys } = setup();
      emit({ type: "MailChanged" });
      vi.runAllTimers();
      expect(invalidatedKeys()).toEqual(
        expect.arrayContaining([JSON.stringify(["mailbox"]), JSON.stringify(["shell"])]),
      );
    } finally {
      vi.useRealTimers();
    }
  });

  test("important breakthrough refreshes now and the parcels", () => {
    vi.useFakeTimers();
    try {
      const { emit, invalidates } = setup();
      emit({
        type: "ImportantBreakthrough",
        account_id: "synthetic",
        message_id: "msg-1",
        thread_id: "thr-1",
        sender_name: "Bank Alerts",
        sender_email: "alerts@bank.example",
        subject: "Fraud alert",
        level: "urgent",
        reason: "Urgent fraud alert needs review.",
      });
      vi.runAllTimers();
      expect(invalidates(["now"])).toBe(true);
      expect(invalidates(["deliveries"])).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });

  test("a hidden tab waits until it is visible, then reads the mail that changed", async () => {
    vi.useFakeTimers();
    const visibility = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const readList = vi.fn<() => Promise<string>>(async () => "list");
    const List = () => {
      useQuery({ queryKey: ["mailbox"], queryFn: readList, staleTime: Infinity });
      return null;
    };
    const view = render(
      <QueryClientProvider client={queryClient}>
        <Harness />
        <List />
      </QueryClientProvider>,
    );
    try {
      await vi.advanceTimersByTimeAsync(0);
      expect(readList).toHaveBeenCalledTimes(1);

      events.handler?.({ type: "MailChanged" });
      await vi.advanceTimersByTimeAsync(5_000);
      expect(readList).toHaveBeenCalledTimes(1);

      visibility.mockReturnValue("visible");
      document.dispatchEvent(new Event("visibilitychange"));
      await vi.advanceTimersByTimeAsync(0);
      expect(readList).toHaveBeenCalledTimes(2);
    } finally {
      view.unmount();
      visibility.mockRestore();
      vi.useRealTimers();
    }
  });

  test("approved-send events distinguish waiting, acceptance and action required", () => {
    const { emit, invalidatedKeys } = setup();
    const identity = {
      operation_id: "synthetic:2",
      operation: "send_recovery",
      account_id: "synthetic",
    };
    emit({
      ...identity,
      type: "OperationProgress",
      current: 1,
      total: 12,
      message: "Automatic retry at 12:15 UTC",
    });
    expect(toastMock.info).toHaveBeenCalledWith(
      "Waiting for the mail provider",
      expect.objectContaining({ description: "Automatic retry at 12:15 UTC" }),
    );
    expect(toastMock.success).not.toHaveBeenCalled();
    emit({ ...identity, type: "OperationCompleted", message: "Provider accepted" });
    expect(toastMock.success).toHaveBeenCalledWith(
      "Message sent",
      expect.objectContaining({ id: "send-recovery:synthetic:2" }),
    );
    expect(invalidatedKeys()).toContain(JSON.stringify(["send-outcome"]));
    expect(invalidatedKeys()).toContain(JSON.stringify(["mailbox"]));
    emit({
      ...identity,
      type: "OperationFailed",
      error: "Approval invalidated; review changed draft",
      retryable: false,
    });
    expect(toastMock.error).toHaveBeenCalledWith(
      "A message may not have been sent",
      expect.objectContaining({ description: "Approval invalidated; review changed draft" }),
    );
  });

  test("a send that went out at once is told by the page that sent it, not by every tab", () => {
    const { emit, invalidatedKeys } = setup();
    emit({
      operation_id: "straight:1",
      operation: "send_recovery",
      account_id: "synthetic",
      type: "OperationCompleted",
      message: "Provider accepted",
    });
    expect(toastMock.success).not.toHaveBeenCalled();
    expect(invalidatedKeys()).toContain(JSON.stringify(["mailbox"]));
  });

  test("a sync burst across accounts refetches mail once", () => {
    vi.useFakeTimers();
    try {
      const { emit, invalidatedKeys } = setup();
      emit({ type: "SyncCompleted", account_id: "a", messages_synced: 0 });
      emit({ type: "SyncCompleted", account_id: "b", messages_synced: 2 });
      emit({ type: "NewMessages", envelopes: [] });
      expect(invalidatedKeys()).toEqual([]);

      vi.advanceTimersByTime(250);
      expect(invalidatedKeys().filter((key) => key === '["mailbox"]')).toHaveLength(1);
    } finally {
      vi.useRealTimers();
    }
  });

  test("MutationReconciliationFailed rolls back the affected surfaces and warns", () => {
    const { emit, invalidatedKeys } = setup();
    emit({
      type: "MutationReconciliationFailed",
      client_correlation_id: "corr-1",
      error_summary: "Gmail rejected the archive",
    });

    const keys = invalidatedKeys();
    expect(keys).toContain(JSON.stringify(["mailbox"]));
    expect(keys).toContain(JSON.stringify(["thread"]));
    expect(keys).toContain(JSON.stringify(["search"]));
    expect(keys).not.toContain(JSON.stringify(["settings"]));
    expect(toastMock.error).toHaveBeenCalledWith("Action didn't stick: Gmail rejected the archive");
  });

  test("EventsLagged invalidates every query but open drafts for a full resync", () => {
    vi.useFakeTimers();
    const { emit, invalidates } = setup();
    emit({ type: "EventsLagged", skipped: 512 });
    vi.runAllTimers();
    vi.useRealTimers();

    for (const key of [["mailbox"], ["thread"], ["settings"], ["desk"], ["gists", "x"]]) {
      expect(invalidates(key)).toBe(true);
    }
    expect(invalidates(["compose-session", "reply:1"], { keepThroughGaps: true })).toBe(false);
    expect(toastMock.error).not.toHaveBeenCalled();
  });
});
