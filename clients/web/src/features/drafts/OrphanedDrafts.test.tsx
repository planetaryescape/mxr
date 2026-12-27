/* @vitest-environment jsdom */
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { OrphanedDrafts } from "./OrphanedDrafts";
import { fetchSendOutcome, readSendReferences, recoverSendOutcome } from "./sendOutcomes";

vi.mock("./api", () => ({
  fetchOrphanedDrafts: vi.fn<typeof import("./api").fetchOrphanedDrafts>().mockResolvedValue([]),
}));
vi.mock("./sendOutcomes", () => ({
  fetchSendOutcome: vi.fn<typeof import("./sendOutcomes").fetchSendOutcome>(),
  readSendReferences: vi.fn<typeof import("./sendOutcomes").readSendReferences>(),
  recoverSendOutcome: vi.fn<typeof import("./sendOutcomes").recoverSendOutcome>(),
}));
const reference = {
  operationId: "synthetic-draft:2",
  accountId: "synthetic-account",
  draftId: "synthetic-draft",
};
const unknown = {
  account_id: reference.accountId,
  draft_id: reference.draftId,
  identity: { operation_id: reference.operationId, expected_revision: 2 },
  state: "unknown" as const,
  local_message_id: null,
};

beforeEach(() => {
  vi.mocked(readSendReferences).mockReturnValue([reference]);
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});
function show() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <OrphanedDrafts />
    </QueryClientProvider>,
  );
}

test("legacy recovery previews before confirming the exact evidence fingerprint", async () => {
  vi.mocked(fetchSendOutcome).mockResolvedValue({ kind: "SendOutcome", outcome: unknown });
  vi.mocked(recoverSendOutcome)
    .mockResolvedValueOnce({
      kind: "SendRecoveryPreview",
      outcome: unknown,
      recoverable: true,
      reason: "local_gmail_gate_proves_non_submission",
      evidence_sha256: "synthetic-proof-hash",
    })
    .mockResolvedValueOnce({ kind: "SendOutcome", outcome: { ...unknown, state: "waiting" } });
  show();
  fireEvent.click(await screen.findByRole("button", { name: "See if it is safe to send" }));
  await waitFor(() => expect(recoverSendOutcome).toHaveBeenCalledWith(reference, undefined));
  expect(await screen.findByText(/safe to finish sending/)).toBeTruthy();
  fireEvent.click(await screen.findByRole("button", { name: "Finish sending" }));
  await waitFor(() =>
    expect(recoverSendOutcome).toHaveBeenCalledWith(reference, "synthetic-proof-hash"),
  );
  expect(recoverSendOutcome).toHaveBeenCalledTimes(2);
});

test("a message that was sent is not listed for checking", async () => {
  vi.mocked(fetchSendOutcome).mockResolvedValue({
    kind: "SendOutcome",
    outcome: { ...unknown, state: "accepted" },
  });
  show();
  await waitFor(() => expect(fetchSendOutcome).toHaveBeenCalled());
  await act(async () => {});
  expect(screen.queryByRole("list")).not.toBeInTheDocument();
});
