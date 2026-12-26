import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import type { UnsubscribePurgeResponse } from "@/features/mailbox/api";
import type { MessageRowView } from "@/features/mailbox/types";
import { runLatestUndo, useUndo } from "@/state/undoStore";

import { targetFromRows } from "../target";
import { UnsubscribeDialog } from "./UnsubscribeDialog";

type PurgeInput = {
  address: string;
  accountId?: string;
  dryRun?: boolean;
  archiveOnNoMethod?: boolean;
};

const api = vi.hoisted(() => ({
  undoMutation: vi.fn<(id: string) => Promise<void>>(),
  unsubscribeAndClearSender: vi.fn<(input: PurgeInput) => Promise<UnsubscribePurgeResponse>>(),
  unsubscribeFromSender:
    vi.fn<
      (input: {
        messageId: string;
        archive: boolean;
      }) => Promise<{ ok: boolean; open_url?: string }>
    >(),
}));
vi.mock("@/features/mailbox/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/features/mailbox/api")>()),
  ...api,
}));

const toast = vi.hoisted(() => ({
  success:
    vi.fn<
      (message: string, options?: { action?: { label: string; onClick: () => void } }) => void
    >(),
  error: vi.fn<(message: string, options?: unknown) => void>(),
  info: vi.fn<
    (message: string, options?: { action?: { label: string; onClick: () => void } }) => void
  >(),
  dismiss: vi.fn<() => void>(),
}));
vi.mock("sonner", () => ({ toast }));

const newsletter: MessageRowView = {
  id: "msg-9",
  kind: "thread",
  account_id: "acc-1",
  thread_id: "thread-9",
  provider_id: "p9",
  sender: "Weekly Digest <news@digest.example>",
  subject: "This week",
  snippet: "",
  date: "2026-09-26T10:00:00Z",
  date_label: "",
  date_full: "",
  date_relative: "",
  unread: true,
  starred: false,
  has_attachments: false,
  message_ids: ["msg-9"],
};

function preview(overrides: Partial<NonNullable<UnsubscribePurgeResponse["result"]>> = {}) {
  return {
    ok: true,
    result: {
      address: "news@digest.example",
      status: "preview",
      dry_run: false,
      query: "from:news@digest.example",
      method: { OneClick: { url: "https://digest.example/u" } },
      message_count: 12,
      archived_count: 0,
      preview_token: "tok-1",
      ...overrides,
    },
  } satisfies UnsubscribePurgeResponse;
}

let onClose: ReturnType<typeof vi.fn<() => void>>;
let onDone: ReturnType<typeof vi.fn<() => void>>;

function renderDialog() {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={qc}>
      <UnsubscribeDialog
        target={targetFromRows([newsletter], "list")}
        onClose={onClose}
        onDone={onDone}
      />
    </QueryClientProvider>,
  );
}

function press(key: string) {
  fireEvent.keyDown(screen.getByRole("dialog"), { key });
}

beforeEach(() => {
  onClose = vi.fn<() => void>();
  onDone = vi.fn<() => void>();
  useUndo.setState({ lastMutationId: null, lastUndo: null });
  api.unsubscribeFromSender.mockResolvedValue({ ok: true });
});

afterEach(() => {
  vi.useRealTimers();
  vi.clearAllMocks();
});

describe("UnsubscribeDialog", () => {
  test("e archives exactly the newsletters that the preview counted, with undo", async () => {
    api.unsubscribeAndClearSender
      .mockResolvedValueOnce(preview())
      .mockResolvedValueOnce(preview({ archived_count: 12, mutation_id: "mut-7" }));
    renderDialog();
    await screen.findByText("Unsubscribe and archive 12 messages");
    expect(screen.getByText(/Other mail from this address stays/)).toBeVisible();

    press("e");

    expect(onClose).toHaveBeenCalled();
    expect(onDone).toHaveBeenCalled();
    expect(api.unsubscribeAndClearSender).toHaveBeenLastCalledWith({
      address: "news@digest.example",
      accountId: "acc-1",
      archiveOnNoMethod: false,
      previewToken: "tok-1",
    });
    await vi.waitFor(() =>
      expect(toast.success).toHaveBeenCalledWith(
        "Unsubscribed and archived 12 messages",
        expect.objectContaining({ action: expect.objectContaining({ label: "Undo archive" }) }),
      ),
    );
    expect(useUndo.getState().lastMutationId).toBe("mut-7");
    expect(api.unsubscribeFromSender).not.toHaveBeenCalled();

    vi.setSystemTime(Date.now() + 60_000);
    expect(runLatestUndo()).toBeNull();
    toast.success.mock.lastCall?.[1]?.action?.onClick();
    await Promise.resolve();
    expect(api.undoMutation).not.toHaveBeenCalled();
  });

  test("u unsubscribes and keeps existing mail", async () => {
    api.unsubscribeAndClearSender.mockResolvedValue(preview());
    renderDialog();
    await screen.findByText("Unsubscribe and archive 12 messages");

    press("u");

    expect(api.unsubscribeFromSender).toHaveBeenCalledWith({
      messageId: "msg-9",
    });
    expect(api.unsubscribeAndClearSender).toHaveBeenCalledTimes(1);
    expect(onDone).not.toHaveBeenCalled();
    await vi.waitFor(() =>
      expect(toast.success).toHaveBeenCalledWith("Unsubscribed from Weekly Digest"),
    );
  });

  test("a remote session gets the sender's page back and opens it on this device", async () => {
    const page = "https://digest.example/leave";
    const open = vi.spyOn(window, "open").mockReturnValue(null);
    api.unsubscribeAndClearSender
      .mockResolvedValueOnce(preview({ method: { HttpLink: { url: page } }, open_url: page }))
      .mockResolvedValueOnce(
        preview({
          status: "open_page",
          method: { HttpLink: { url: page } },
          archived_count: 12,
          mutation_id: "mut-8",
          open_url: page,
        }),
      );
    renderDialog();
    await screen.findByText("Unsubscribe and archive 12 messages");

    press("e");

    expect(open).toHaveBeenCalledWith(page, "_blank", "noopener,noreferrer");
    await vi.waitFor(() =>
      expect(toast.success).toHaveBeenCalledWith(
        "Opened the unsubscribe page and archived 12 messages",
        expect.objectContaining({ action: expect.objectContaining({ label: "Undo archive" }) }),
      ),
    );
    expect(toast.info).not.toHaveBeenCalled();
    open.mockRestore();
  });

  test("u offers to open the page the host handed back instead of claiming success", async () => {
    const page = "https://digest.example/leave";
    const open = vi.spyOn(window, "open").mockReturnValue(null);
    api.unsubscribeAndClearSender.mockResolvedValue(preview());
    api.unsubscribeFromSender.mockResolvedValue({ ok: true, open_url: page });
    renderDialog();
    await screen.findByText("Unsubscribe and archive 12 messages");

    press("u");

    await vi.waitFor(() =>
      expect(toast.info).toHaveBeenCalledWith(
        "Open the unsubscribe page for Weekly Digest to finish.",
        expect.objectContaining({ action: expect.objectContaining({ label: "Open page" }) }),
      ),
    );
    expect(toast.success).not.toHaveBeenCalled();
    expect(open).not.toHaveBeenCalled();
    toast.info.mock.lastCall?.[1]?.action?.onClick();
    expect(open).toHaveBeenCalledWith(page, "_blank", "noopener,noreferrer");
    open.mockRestore();
  });

  test("a sender with no unsubscribe method says archiving is all it does", async () => {
    api.unsubscribeAndClearSender
      .mockResolvedValueOnce(preview({ status: "no_method", method: "None", message_count: 3 }))
      .mockResolvedValueOnce(preview({ status: "no_method", archived_count: 3 }));
    renderDialog();

    expect(await screen.findByText(/No unsubscribe link found/)).toBeVisible();
    press("e");

    expect(api.unsubscribeAndClearSender).toHaveBeenLastCalledWith(
      expect.objectContaining({ archiveOnNoMethod: true }),
    );
    await vi.waitFor(() =>
      expect(toast.success).toHaveBeenCalledWith("Archived 3 messages", expect.anything()),
    );
  });
});
