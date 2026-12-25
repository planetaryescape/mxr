/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { getRegistry, snapshotActionContext } from "@/lib/actions";
import { installKeyDispatcher } from "@/lib/keys/dispatcher";
import { useUndo } from "@/state/undoStore";

import { ScreenerRoute } from "./ScreenerRoute";

const accounts = vi.hoisted(() => ({
  fetchAccounts: vi.fn<() => Promise<unknown>>(),
}));

const screener = vi.hoisted(() => ({
  fetchScreenerQueue: vi.fn<(accountId: string) => Promise<unknown>>(),
  setScreenerDecision:
    vi.fn<
      (input: { accountId: string; senderEmail: string; disposition: string }) => Promise<unknown>
    >(),
  fetchScreenerDecisions: vi.fn<(accountId: string) => Promise<unknown>>(),
  clearScreenerDecision:
    vi.fn<(input: { accountId: string; senderEmail: string }) => Promise<unknown>>(),
}));

vi.mock("@/features/accounts/api", () => ({
  fetchAccounts: accounts.fetchAccounts,
}));

vi.mock("./api", () => ({
  fetchScreenerQueue: screener.fetchScreenerQueue,
  setScreenerDecision: screener.setScreenerDecision,
  fetchScreenerDecisions: screener.fetchScreenerDecisions,
  clearScreenerDecision: screener.clearScreenerDecision,
}));

vi.mock("sonner", () => ({
  toast: {
    success: vi.fn<(message: string) => void>(),
    error: vi.fn<(message: string, options?: unknown) => void>(),
    info: vi.fn<(message: string, options?: unknown) => void>(),
    loading: vi.fn<(message: string) => void>(),
    dismiss: vi.fn<(id?: string) => void>(),
    getToasts: vi.fn<() => { id: string }[]>(() => []),
  },
}));

let uninstall: () => void = () => {};

function renderWithQueryClient(children: ReactNode) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  render(<QueryClientProvider client={queryClient}>{children}</QueryClientProvider>);
  return queryClient;
}

describe("ScreenerRoute", () => {
  beforeEach(() => {
    accounts.fetchAccounts.mockResolvedValue({
      accounts: [
        {
          account_id: "account-1",
          name: "Work",
          email: "me@example.com",
          provider_kind: "fake",
          enabled: true,
          is_default: true,
        },
      ],
    });
    screener.fetchScreenerQueue.mockResolvedValue({
      entries: [
        {
          sender_email: "unknown@example.com",
          display_name: "Unknown Sender",
          message_count: 3,
          latest_subject: "Question",
          latest_at: "2026-05-11T10:00:00Z",
        },
      ],
    });
    screener.setScreenerDecision.mockResolvedValue({ ok: true });
    screener.fetchScreenerDecisions.mockResolvedValue({
      decisions: [
        {
          account_id: "account-1",
          sender_email: "spammer@example.com",
          disposition: "deny",
          decided_at: "2026-05-10T08:00:00Z",
        },
      ],
    });
    screener.clearScreenerDecision.mockResolvedValue({ ok: true });
  });

  beforeEach(() => {
    uninstall = installKeyDispatcher(window, {
      registry: getRegistry(),
      context: snapshotActionContext,
    });
  });

  afterEach(() => {
    uninstall();
    vi.useRealTimers();
    vi.clearAllMocks();
  });

  test("j moves the cursor before deciding, and a failure is reported", async () => {
    screener.fetchScreenerQueue.mockResolvedValue({
      entries: [
        {
          sender_email: "first@example.com",
          display_name: "First",
          message_count: 1,
          latest_subject: "Hi",
          latest_at: "2026-05-11T10:00:00Z",
        },
        {
          sender_email: "second@example.com",
          display_name: "Second",
          message_count: 2,
          latest_subject: "Hello",
          latest_at: "2026-05-11T11:00:00Z",
        },
      ],
    });
    screener.setScreenerDecision.mockRejectedValue(new Error("daemon said no"));
    const { toast } = await import("sonner");
    renderWithQueryClient(<ScreenerRoute />);

    expect(await screen.findByText("Second")).toBeVisible();
    expect(screen.getByText("1 message", { exact: false })).toBeVisible();
    fireEvent.keyDown(window, { key: "j" });
    fireEvent.keyDown(window, { key: "d" });

    await waitFor(() => {
      expect(screener.setScreenerDecision).toHaveBeenCalledWith({
        accountId: "account-1",
        senderEmail: "second@example.com",
        disposition: "deny",
      });
    });
    await waitFor(() => expect(toast.error).toHaveBeenCalled());
    expect(await screen.findByText("Second")).toBeVisible();
  });

  test("a decided sender leaves before the daemon answers, and undo puts it back", async () => {
    let answer: ((value: unknown) => void) | undefined;
    screener.setScreenerDecision.mockReturnValue(
      new Promise((resolve) => {
        answer = resolve;
      }),
    );
    renderWithQueryClient(<ScreenerRoute />);

    expect(await screen.findByText("Unknown Sender")).toBeVisible();
    fireEvent.keyDown(window, { key: "a" });
    await waitFor(() => expect(screen.queryByText("Unknown Sender")).toBeNull());

    screener.fetchScreenerQueue.mockResolvedValue({ entries: [] });
    answer?.({ ok: true });
    await waitFor(() => expect(useUndo.getState().lastUndo).not.toBeNull());
    await screen.findByText("Nobody is waiting");
    screener.fetchScreenerQueue.mockReturnValue(new Promise(() => {}));
    void useUndo.getState().lastUndo?.();

    expect(await screen.findByText("Unknown Sender")).toBeVisible();
    await waitFor(() =>
      expect(screener.clearScreenerDecision).toHaveBeenCalledWith({
        accountId: "account-1",
        senderEmail: "unknown@example.com",
        expiresAt: expect.any(Number),
      }),
    );
  });

  test("Undo that expires during query cancellation keeps the sender screened", async () => {
    vi.setSystemTime(new Date());
    useUndo.getState().recordNoUndo();
    const client = renderWithQueryClient(<ScreenerRoute />);
    expect(await screen.findByText("Unknown Sender")).toBeVisible();
    screener.fetchScreenerQueue.mockResolvedValue({ entries: [] });
    fireEvent.keyDown(window, { key: "a" });
    await waitFor(() => expect(useUndo.getState().lastUndo).toBeTypeOf("function"));
    await screen.findByText("Nobody is waiting");
    screener.fetchScreenerQueue.mockClear();

    let finishCancellation!: () => void;
    const cancel = vi
      .spyOn(client, "cancelQueries")
      .mockReturnValueOnce(new Promise((resolve) => (finishCancellation = resolve)));
    const setQueryData = vi.spyOn(client, "setQueryData");
    vi.setSystemTime(Date.now() + 59_999);
    const reversed = useUndo.getState().lastUndo?.();
    await waitFor(() => expect(cancel).toHaveBeenCalledTimes(1));
    vi.setSystemTime(Date.now() + 1);
    finishCancellation();

    await expect(reversed).resolves.toBe(false);
    expect(setQueryData).not.toHaveBeenCalled();
    expect(screener.clearScreenerDecision).not.toHaveBeenCalled();
    expect(screener.fetchScreenerQueue).toHaveBeenCalled();
    expect(screen.getByText("Nobody is waiting")).toBeVisible();
  });

  test("a second key for a sender being decided sends nothing", async () => {
    screener.setScreenerDecision.mockReturnValue(new Promise(() => {}));
    renderWithQueryClient(<ScreenerRoute />);
    expect(await screen.findByText("Unknown Sender")).toBeVisible();

    fireEvent.keyDown(window, { key: "a" });
    fireEvent.keyDown(window, { key: "d" });

    await waitFor(() => expect(screen.queryByText("Unknown Sender")).not.toBeInTheDocument());
    expect(screener.setScreenerDecision).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ disposition: "allow" }),
    );
  });

  test("a decided sender can go back to waiting", async () => {
    renderWithQueryClient(<ScreenerRoute />);

    const decisionsTab = await screen.findByRole("tab", { name: "Decided" });
    fireEvent.click(decisionsTab);

    expect(await screen.findByText("spammer@example.com")).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: "Decide again about spammer@example.com" }));

    await waitFor(() => {
      expect(screener.clearScreenerDecision).toHaveBeenCalledWith({
        accountId: "account-1",
        senderEmail: "spammer@example.com",
      });
    });
  });
});
