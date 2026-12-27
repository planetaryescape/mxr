import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, test, vi } from "vitest";

import { type ExternalToast, toast } from "sonner";

import type { commitUnsubscribePreview, UnsubscribePurgeResponse } from "@/features/mailbox/api";

import { runLatestUndo } from "@/state/undoStore";

import type { ReadingSource } from "./api";
import { ReadingUnsubscribeDialog } from "./ReadingDialogs";

const api = vi.hoisted(() => ({
  commitUnsubscribePreview: vi.fn<typeof commitUnsubscribePreview>(),
  unsubscribeAndClearSender: vi.fn<(input: unknown) => Promise<UnsubscribePurgeResponse>>(),
  unsubscribeFromSender: vi.fn<(input: unknown) => Promise<unknown>>(),
  undoMutation: vi.fn<(id: string, expiresAt: number) => Promise<unknown>>(),
}));
vi.mock("@/features/mailbox/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/features/mailbox/api")>()),
  ...api,
}));
vi.mock("sonner", () => ({
  toast: {
    success: vi.fn<(message: string) => void>(),
    error: vi.fn<(message: string) => void>(),
    info: vi.fn<(message: string, options?: ExternalToast) => void>(),
    dismiss: vi.fn<(id?: string) => void>(),
    loading: vi.fn<(message: string) => void>(),
    getToasts: vi.fn<() => { id: string }[]>(() => []),
  },
}));

const source = {
  account_id: "acc-1",
  sender_email: "news@digest.example",
  name: "Weekly Digest",
  evidence: "You opened 0 of the last 11 issues",
} as ReadingSource;

const preview: UnsubscribePurgeResponse = {
  ok: true,
  result: {
    address: "news@digest.example",
    status: "preview",
    dry_run: true,
    query: "from:news@digest.example",
    method: { OneClick: { url: "https://digest.example/u" } },
    message_count: 12,
    archived_count: 0,
    preview_token: "tok-1",
  },
};

function renderDialog(onClose = vi.fn<() => void>()) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={qc}>
      <ReadingUnsubscribeDialog source={source} onClose={onClose} />
    </QueryClientProvider>,
  );
  return onClose;
}

beforeEach(() => {
  api.unsubscribeAndClearSender.mockReset().mockResolvedValue(preview);
  api.commitUnsubscribePreview.mockReset().mockResolvedValue(preview);
  api.unsubscribeFromSender.mockReset().mockResolvedValue({});
  vi.mocked(toast.success).mockClear();
  vi.mocked(toast.error).mockClear();
  vi.mocked(toast.info).mockClear();
});

describe("ReadingUnsubscribeDialog", () => {
  test("just unsubscribe commits the previewed sender and method while keeping mail", async () => {
    renderDialog();
    const just = screen.getByTestId("unsubscribe-just");
    await vi.waitFor(() => expect(just).toBeEnabled());
    fireEvent.click(just);
    await vi.waitFor(() =>
      expect(api.commitUnsubscribePreview).toHaveBeenLastCalledWith({
        address: "news@digest.example",
        accountId: "acc-1",
        previewToken: "tok-1",
        archive: false,
      }),
    );
    expect(api.unsubscribeFromSender).not.toHaveBeenCalled();
  });

  test("e commits exactly the previewed token and clears the issues", async () => {
    renderDialog();
    await screen.findByText("Unsubscribe and clear 12 issues");
    await vi.waitFor(() => expect(screen.getByTestId("unsubscribe-clear")).toBeEnabled());
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "e" });
    await vi.waitFor(() =>
      expect(api.commitUnsubscribePreview).toHaveBeenLastCalledWith({
        address: "news@digest.example",
        accountId: "acc-1",
        previewToken: "tok-1",
        archive: true,
      }),
    );
    expect(api.unsubscribeFromSender).not.toHaveBeenCalled();
  });
  test("the cleared issues can be brought back", async () => {
    api.commitUnsubscribePreview.mockResolvedValue({
      ok: true,
      result: {
        ...preview.result!,
        status: "unsubscribed",
        archived_count: 12,
        mutation_id: "mut-7",
      },
    });
    renderDialog();
    await vi.waitFor(() => expect(screen.getByTestId("unsubscribe-clear")).toBeEnabled());
    fireEvent.click(screen.getByTestId("unsubscribe-clear"));
    await vi.waitFor(() =>
      expect(toast.info).toHaveBeenCalledWith(
        "Unsubscribed from Weekly Digest and let go of 12 issues",
        expect.objectContaining({ action: expect.anything() }),
      ),
    );
    expect(runLatestUndo()).toBe("mail");
    await vi.waitFor(() =>
      expect(api.undoMutation).toHaveBeenCalledWith(
        "mut-7",
        expect.any(Number),
        expect.any(Number),
      ),
    );
  });

  test("the count names all issues from the sender, not only the inbox", async () => {
    renderDialog();
    expect(await screen.findByText("Also lets go of 12 issues from it.")).toBeVisible();
    expect(screen.getByTestId("unsubscribe-count").textContent).not.toMatch(/inbox/i);
  });

  test("a remote session opens the sender's page on this device, not on the host", async () => {
    const page = "https://digest.example/leave";
    const open = vi.spyOn(window, "open").mockReturnValue(null);
    const linked: UnsubscribePurgeResponse = {
      ok: true,
      result: {
        ...preview.result!,
        method: { HttpLink: { url: page } },
        open_url: page,
      },
    };
    api.unsubscribeAndClearSender.mockResolvedValue(linked);
    api.commitUnsubscribePreview.mockResolvedValue({
      ok: true,
      result: {
        ...linked.result!,
        status: "open_page",
        archived_count: 12,
        mutation_id: "let-go",
        preview_token: null,
      },
    });
    renderDialog();
    await vi.waitFor(() => expect(screen.getByTestId("unsubscribe-clear")).toBeEnabled());
    fireEvent.click(screen.getByTestId("unsubscribe-clear"));
    expect(open).toHaveBeenCalledWith(page, "_blank", "noopener,noreferrer");
    await vi.waitFor(() =>
      expect(toast.success).toHaveBeenCalledWith(
        "Opened the unsubscribe page for Weekly Digest. Finish there.",
      ),
    );
    expect(toast.info).toHaveBeenCalledWith(
      "Let go of 12 issues from Weekly Digest",
      expect.objectContaining({ action: expect.anything() }),
    );
    expect(toast.error).not.toHaveBeenCalled();
    open.mockRestore();
  });

  test("a cached preview cannot commit while a fresh preview is being fetched", async () => {
    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    qc.setQueryData(
      ["reading", "unsubscribe-preview", source.account_id, source.sender_email],
      preview,
    );
    let resolvePreview: ((result: UnsubscribePurgeResponse) => void) | undefined;
    api.unsubscribeAndClearSender.mockReturnValueOnce(
      new Promise((resolve) => {
        resolvePreview = resolve;
      }),
    );
    render(
      <QueryClientProvider client={qc}>
        <ReadingUnsubscribeDialog source={source} onClose={vi.fn<() => void>()} />
      </QueryClientProvider>,
    );
    expect(screen.getByTestId("unsubscribe-just")).toBeDisabled();
    expect(screen.getByTestId("unsubscribe-clear")).toBeDisabled();
    if (!resolvePreview) throw new Error("The preview request must start");
    resolvePreview(preview);
    await vi.waitFor(() => expect(screen.getByTestId("unsubscribe-just")).toBeEnabled());
  });
});
