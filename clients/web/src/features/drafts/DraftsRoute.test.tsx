import { observeWorkspace, resetWorkspaceOwnerForTest } from "@/lib/workspaceOwner";
/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { beforeEach, describe, expect, test, vi } from "vitest";

import { useWaitingSends } from "@/state/waitingSendsStore";
import { fetchSendOutcome } from "./sendOutcomes";
import { DraftsRoute } from "./DraftsRoute";

const api = vi.hoisted(() => ({
  deleteDraft: vi.fn<typeof import("./api").deleteDraft>(),
  fetchDrafts: vi.fn<() => Promise<unknown>>(),
  fetchOrphanedDrafts: vi.fn<() => Promise<unknown[]>>(),
  resetOrphanedDraft: vi.fn<(draftId: string) => Promise<unknown>>(),
  sendStoredDraft: vi.fn<(draftId: string) => Promise<unknown>>(),
  fetchScheduledSends: vi.fn<(account: string | null) => Promise<unknown[]>>(),
  fetchScheduledSendPreview: vi.fn<(draftId: string) => Promise<unknown>>(),
  cancelScheduledSend: vi.fn<(draftId: string) => Promise<unknown>>(),
  retryDraftSync: vi.fn<(draftId: string) => Promise<unknown>>(),
  resolveDraftConflict:
    vi.fn<
      (draftId: string, resolution: string, expectedRevision?: number | null) => Promise<unknown>
    >(),
  fetchDraftSyncStatus: vi.fn<(draftId: string) => Promise<unknown>>(),
}));

vi.mock("./api", () => api);
vi.mock("./sendOutcomes", () => ({
  fetchSendOutcome: vi.fn<typeof fetchSendOutcome>(),
  readSendReferences: () => [],
}));
vi.mock("sonner", () => ({
  toast: {
    error: vi.fn<() => void>(),
    info: vi.fn<() => void>(),
    success: vi.fn<() => void>(),
  },
}));
vi.mock("@tanstack/react-router", () => ({
  Link: ({
    children,
    to,
    params,
    ...props
  }: {
    children: ReactNode;
    to: string;
    params?: Record<string, string>;
  }) => (
    <a href={params?.draftId ? to.replace("$draftId", params.draftId) : to} {...props}>
      {children}
    </a>
  ),
}));

function renderWithClient(node: ReactNode) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(<QueryClientProvider client={client}>{node}</QueryClientProvider>);
}

describe("DraftsRoute", () => {
  beforeEach(() => {
    resetWorkspaceOwnerForTest();
    observeWorkspace({
      target: window.location.origin,
      workspace: {
        workspace_id: "00000000-0000-7000-8000-000000000001",
        recovery_generation: "00000000-0000-7000-8000-000000000002",
      },
    });
    vi.mocked(fetchSendOutcome).mockResolvedValue({ kind: "SendOutcome", outcome: null });
    api.deleteDraft.mockReset();
    vi.mocked(fetchSendOutcome).mockReset();
    vi.mocked(fetchSendOutcome).mockResolvedValue({ kind: "SendOutcome", outcome: null });
    api.deleteDraft.mockResolvedValue({ ok: true });
    api.fetchDrafts.mockReset();
    api.fetchOrphanedDrafts.mockReset();
    api.fetchOrphanedDrafts.mockResolvedValue([]);
    api.resetOrphanedDraft.mockReset();
    api.resetOrphanedDraft.mockResolvedValue({ kind: "Ack" });
    api.sendStoredDraft.mockReset();
    api.sendStoredDraft.mockResolvedValue({ kind: "SendReceipt" });
    api.fetchScheduledSends.mockReset();
    api.fetchScheduledSends.mockResolvedValue([]);
    api.fetchScheduledSendPreview.mockReset();
    api.fetchScheduledSendPreview.mockResolvedValue({
      body: "Scheduled letter body",
      from: "alex@example.com",
      attachments: [],
    });
    api.cancelScheduledSend.mockReset();
    api.cancelScheduledSend.mockResolvedValue({ ok: true });
    api.retryDraftSync.mockReset();
    api.retryDraftSync.mockResolvedValue({ status: { state: "synced" } });
    api.resolveDraftConflict.mockReset();
    api.resolveDraftConflict.mockResolvedValue({ ok: true });
    api.fetchDraftSyncStatus.mockReset();
    api.fetchDraftSyncStatus.mockResolvedValue(null);
  });

  test("lists scheduled sends at the top and cancels one", async () => {
    api.fetchDrafts.mockResolvedValue({ drafts: [] });
    api.fetchScheduledSends.mockResolvedValue([
      {
        draft_id: "draft-9",
        account_id: "account-1",
        send_at: new Date(Date.now() + 3 * 3_600_000).toISOString(),
        subject: "Launch note",
        to: [{ name: "Ada", email: "ada@example.com" }],
        cc: [],
        bcc: [],
        last_attempt_at: null,
        last_attempt_outcome: "failed",
      },
    ]);
    renderWithClient(<DraftsRoute />);

    expect(await screen.findByText("Launch note")).toBeVisible();
    expect(screen.getByText(/in 3 hours/)).toBeVisible();
    expect(screen.getByText(/last attempt failed/i)).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: "Cancel send" }));

    await waitFor(() => expect(api.cancelScheduledSend).toHaveBeenCalledWith("draft-9"));
  });

  test("removes a stale scheduled send row when another window already cancelled it", async () => {
    const staleError = Object.assign(new Error("Send is not scheduled"), {
      status: 404,
      code: "send_not_scheduled",
    });
    api.cancelScheduledSend.mockRejectedValueOnce(staleError);
    api.fetchDrafts.mockResolvedValue({ drafts: [] });
    api.fetchScheduledSends
      .mockResolvedValueOnce([
        {
          draft_id: "draft-stale",
          account_id: "account-1",
          send_at: new Date(Date.now() + 3_600_000).toISOString(),
          subject: "Already stopped",
          to: [{ name: "Ada", email: "ada@example.com" }],
          cc: [],
          bcc: [],
        },
      ])
      .mockResolvedValue([]);
    renderWithClient(<DraftsRoute />);

    expect(await screen.findByText("Already stopped")).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: "Cancel send" }));

    await waitFor(() => expect(screen.queryByText("Already stopped")).not.toBeInTheDocument());
  });

  test("opens a scheduled letter to read its subject, recipients, time, and body", async () => {
    api.fetchDrafts.mockResolvedValue({ drafts: [] });
    api.fetchScheduledSends.mockResolvedValue([
      {
        draft_id: "draft-read",
        account_id: "account-1",
        send_at: new Date(Date.now() + 2 * 3_600_000).toISOString(),
        subject: "Board update",
        to: [{ name: "Ada", email: "ada@example.com" }],
        cc: [{ name: "Grace", email: "grace@example.com" }],
        bcc: [],
      },
    ]);
    api.fetchScheduledSendPreview.mockResolvedValue({
      body: "Here are the quarterly numbers.",
      from: "alex@example.com",
      attachments: ["summary.pdf"],
    });
    renderWithClient(<DraftsRoute />);

    fireEvent.click(
      await screen.findByRole("button", { name: /^Read scheduled message: Board update/ }),
    );

    expect(await screen.findByRole("dialog", { name: "Board update" })).toBeVisible();
    expect(screen.getByText("Ada <ada@example.com>")).toBeVisible();
    expect(screen.getByText("Grace <grace@example.com>")).toBeVisible();
    expect(await screen.findByText("Here are the quarterly numbers.")).toBeVisible();
    expect(screen.getByText("summary.pdf")).toBeVisible();
  });

  test("returns keyboard focus to the scheduled message trigger when pressing Escape", async () => {
    api.fetchDrafts.mockResolvedValue({ drafts: [] });
    api.fetchScheduledSends.mockResolvedValue([
      {
        draft_id: "draft-read-esc",
        account_id: "account-1",
        send_at: new Date(Date.now() + 2 * 3_600_000).toISOString(),
        subject: "Board update",
        to: [{ name: "Ada", email: "ada@example.com" }],
        cc: [],
        bcc: [],
      },
    ]);
    renderWithClient(<DraftsRoute />);

    const trigger = await screen.findByRole("button", {
      name: /^Read scheduled message: Board update/,
    });
    trigger.focus();
    fireEvent.click(trigger);

    const dialog = await screen.findByRole("dialog", { name: "Board update" });
    expect(dialog).toBeVisible();

    fireEvent.keyDown(dialog, { key: "Escape" });

    await waitFor(() => expect(screen.queryByRole("dialog", { name: "Board update" })).toBeNull());
    await waitFor(() => expect(trigger).toHaveFocus());
  });

  test("cancelling a send that counts down in this window also ends its countdown", async () => {
    const onUndo = vi.fn<() => void>();
    const deadline = Date.now() + 10_000;
    useWaitingSends.setState({
      waiting: [
        {
          id: 1,
          summary: "To Ada",
          draftId: "draft-9",
          seconds: 10,
          deadline,
          onUndo,
          onAskedFor: vi.fn<() => void>(),
        },
      ],
    });
    api.cancelScheduledSend.mockClear();
    api.fetchDrafts.mockResolvedValue({ drafts: [] });
    api.fetchScheduledSends.mockResolvedValue([
      { draft_id: "draft-9", send_at: new Date(deadline).toISOString(), subject: "Launch note" },
    ]);
    renderWithClient(<DraftsRoute />);

    fireEvent.click(await screen.findByRole("button", { name: "Cancel send" }));
    expect(onUndo).toHaveBeenCalledOnce();
    expect(api.cancelScheduledSend).not.toHaveBeenCalled();
    useWaitingSends.setState({ waiting: [] });
  });

  test("a message that waits to be sent is listed only as scheduled", async () => {
    api.fetchDrafts.mockResolvedValue({
      drafts: [
        { id: "draft-9", subject: "Launch note", recipients: "ada@example.com" },
        { id: "draft-2", subject: "Still writing", recipients: "ada@example.com" },
      ],
    });
    api.fetchScheduledSends.mockResolvedValue([
      {
        draft_id: "draft-9",
        send_at: new Date(Date.now() + 30_000).toISOString(),
        subject: "Launch note",
      },
    ]);
    renderWithClient(<DraftsRoute />);

    expect(await screen.findByRole("button", { name: "Cancel send" })).toBeVisible();
    expect(await screen.findByText("Still writing")).toBeVisible();
    expect(screen.getAllByText("Launch note")).toHaveLength(1);
  });

  test("confirms before permanently deleting a local draft", async () => {
    api.fetchDrafts.mockResolvedValue({
      drafts: [
        {
          id: "draft-1",
          revision: 1,
          account_id: "account-1",
          subject: "Old version",
          recipients: "buwang@example.com",
          updated_at: "2026-08-05T09:00:00Z",
          updated_at_label: "Today",
          updated_at_full: "5 Aug 2026, 10:00",
          updated_at_relative: "edited 2m ago",
          attachment_count: 0,
          content_kind: "markdown",
          inline_asset_count: 0,
        },
      ],
    });
    renderWithClient(<DraftsRoute />);

    fireEvent.click(await screen.findByRole("button", { name: "Delete draft Old version" }));
    expect(api.deleteDraft).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Delete draft" }));

    await waitFor(() =>
      expect(api.deleteDraft.mock.calls[0]?.[0]).toMatchObject({ id: "draft-1", revision: 1 }),
    );
  });

  test("shows sync states and triggers retry and conflict resolution actions", async () => {
    api.fetchDrafts.mockResolvedValue({
      drafts: [
        {
          id: "draft-local",
          revision: 1,
          account_id: "account-1",
          subject: "SMTP only note",
          recipients: "ada@example.com",
          updated_at: "2026-08-05T08:59:00Z",
          updated_at_label: "Today",
          updated_at_full: "5 Aug 2026, 09:59",
          updated_at_relative: "edited 3m ago",
          attachment_count: 0,
          content_kind: "markdown",
          inline_asset_count: 0,
          sync_state: "local_only",
        },
        {
          id: "draft-failed",
          revision: 2,
          account_id: "account-1",
          subject: "Offline note",
          recipients: "ada@example.com",
          updated_at: "2026-08-05T09:00:00Z",
          updated_at_label: "Today",
          updated_at_full: "5 Aug 2026, 10:00",
          updated_at_relative: "edited 2m ago",
          attachment_count: 0,
          content_kind: "markdown",
          inline_asset_count: 0,
          sync_state: "failed",
          sync_error: "network offline",
        },
        {
          id: "draft-conflict",
          revision: 3,
          account_id: "account-1",
          subject: "Edited both sides",
          recipients: "ada@example.com",
          updated_at: "2026-08-05T09:01:00Z",
          updated_at_label: "Today",
          updated_at_full: "5 Aug 2026, 10:01",
          updated_at_relative: "edited 1m ago",
          attachment_count: 0,
          content_kind: "markdown",
          inline_asset_count: 0,
          sync_state: "conflicted",
          conflict: {
            remote_revision: "100:42:Drafts",
            remote_deleted: false,
            remote_sent: false,
            detected_at: "2026-08-05T09:01:00Z",
            subject: "Apple Mail subject",
          },
        },
      ],
    });
    renderWithClient(<DraftsRoute />);

    expect(await screen.findByText("on this computer")).toBeVisible();
    expect(screen.getByText("not saved online")).toBeVisible();
    expect(screen.getByText("two versions")).toBeVisible();

    fireEvent.click(screen.getByRole("button", { name: "Save again" }));
    await waitFor(() => expect(api.retryDraftSync).toHaveBeenCalledWith("draft-failed"));

    fireEvent.click(screen.getByRole("button", { name: "Keep this version" }));
    await waitFor(() =>
      expect(api.resolveDraftConflict).toHaveBeenCalledWith("draft-conflict", "keep_local", 3),
    );

    const resolveCallsBeforeKeepRemote = api.resolveDraftConflict.mock.calls.length;
    fireEvent.click(screen.getByRole("button", { name: "Use the other version" }));
    expect(api.resolveDraftConflict).toHaveBeenCalledTimes(resolveCallsBeforeKeepRemote);
    expect(screen.getByText("Use the other version?")).toBeVisible();
    expect(screen.getByText(/Edited both sides.*Apple Mail subject/i)).toBeVisible();

    api.resolveDraftConflict.mockRejectedValueOnce(new Error("stale revision"));
    const fetchCallsBeforeError = api.fetchDrafts.mock.calls.length;
    fireEvent.click(screen.getByRole("button", { name: "Replace this version" }));
    await waitFor(() =>
      expect(api.resolveDraftConflict).toHaveBeenCalledWith("draft-conflict", "keep_remote", 3),
    );
    await waitFor(() =>
      expect(api.fetchDrafts.mock.calls.length).toBeGreaterThan(fetchCallsBeforeError),
    );
  });

  describe("drafts stuck mid-send", () => {
    const orphan = {
      id: "draft-7",
      account_id: "account-1",
      subject: "Contract signed",
      to: [{ name: "Lee", email: "lee@example.com" }],
      updated_at: new Date(Date.now() - 2 * 3_600_000).toISOString(),
    };

    beforeEach(() => {
      api.fetchDrafts.mockResolvedValue({ drafts: [] });
    });

    test("uncertain sends only expose an outcome query", async () => {
      vi.mocked(fetchSendOutcome).mockResolvedValue({
        kind: "SendOutcome",
        outcome: {
          account_id: "account-1",
          draft_id: "draft-7",
          identity: { operation_id: "draft:draft-7", expected_revision: 1 },
          state: "unknown",
          local_message_id: null,
        },
      });
      api.fetchOrphanedDrafts.mockResolvedValue([orphan]);
      renderWithClient(<DraftsRoute />);
      expect(await screen.findByText("Messages to check")).toBeVisible();
      expect(await screen.findByText(/Don't send it again yet/)).toBeVisible();
      await waitFor(() =>
        expect(fetchSendOutcome).toHaveBeenCalledWith("account-1", "draft:draft-7", {
          target: window.location.origin,
          workspace: {
            workspace_id: "00000000-0000-7000-8000-000000000001",
            recovery_generation: "00000000-0000-7000-8000-000000000002",
          },
        }),
      );
      expect(screen.queryByRole("button", { name: /Reset|Send now/ })).not.toBeInTheDocument();
      expect(api.resetOrphanedDraft).not.toHaveBeenCalled();
      expect(api.sendStoredDraft).not.toHaveBeenCalled();
      fireEvent.click(screen.getByRole("button", { name: "Check again" }));
      await waitFor(() => expect(fetchSendOutcome).toHaveBeenCalledTimes(2));
    });
  });
});
