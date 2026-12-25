/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { useUndo } from "@/state/undoStore";

import type { Delivery } from "./api";
import { DeliveriesRoute } from "./DeliveriesRoute";

const api = vi.hoisted(() => ({
  fetchDeliveries: vi.fn<() => Promise<{ deliveries: unknown[] }>>(),
  resolveDelivery: vi.fn<(id: string) => Promise<unknown>>(),
  dismissDelivery: vi.fn<(id: string) => Promise<unknown>>(),
  reopenDelivery: vi.fn<(id: string) => Promise<unknown>>(),
  scanDeliveries: vi.fn<() => Promise<unknown>>(),
}));
vi.mock("./api", () => api);
vi.mock("@tanstack/react-router", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@tanstack/react-router")>()),
  useNavigate: () => () => undefined,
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

const parcel = (id: string): Delivery => ({
  id,
  account_id: "account-1",
  merchant: id,
  status: "in_transit",
  items: [],
  confidence: 1,
  source: "schema",
  last_event_at: "2026-05-11T10:00:00Z",
  created_at: "2026-05-11T10:00:00Z",
  updated_at: "2026-05-11T10:00:00Z",
  message_ids: [],
});

const names = () => screen.getAllByRole("listitem").map((row) => row.textContent?.slice(0, 5));

function show() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <DeliveriesRoute />
    </QueryClientProvider>,
  );
  return client;
}

beforeEach(() => {
  vi.resetAllMocks();
  useUndo.setState({ lastUndo: null, lastMutationId: null });
  api.fetchDeliveries.mockResolvedValue({
    deliveries: ["Alpha", "Bravo", "Delta"].map(parcel),
  });
  api.reopenDelivery.mockResolvedValue({});
});

afterEach(() => {
  vi.useRealTimers();
});

test("Undo that expires during query cancellation keeps the delivery closed", async () => {
  vi.setSystemTime(new Date());
  api.dismissDelivery.mockResolvedValue({});
  const client = show();
  fireEvent.click(await screen.findByRole("button", { name: "Dismiss Bravo" }));
  api.fetchDeliveries.mockResolvedValue({ deliveries: ["Alpha", "Delta"].map(parcel) });
  await waitFor(() => expect(useUndo.getState().lastUndo).toBeTypeOf("function"));
  await waitFor(() => expect(names()).toEqual(["Alpha", "Delta"]));
  api.fetchDeliveries.mockClear();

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
  expect(api.reopenDelivery).not.toHaveBeenCalled();
  expect(api.fetchDeliveries).toHaveBeenCalled();
  expect(names()).toEqual(["Alpha", "Delta"]);
});

test.each([
  ["Dismiss Bravo", "dismissDelivery"],
  ["Mark Bravo delivered", "resolveDelivery"],
] as const)(
  "%s takes the row out before the daemon answers, and undo returns it",
  async (label, call) => {
    let answer!: () => void;
    api[call].mockReturnValue(new Promise((resolve) => (answer = () => resolve({}))));
    show();
    fireEvent.click(await screen.findByRole("button", { name: label }, { timeout: 5000 }));
    await waitFor(() => expect(names()).toEqual(["Alpha", "Delta"]));

    answer();
    await waitFor(() => expect(useUndo.getState().lastUndo).not.toBeNull());
    await useUndo.getState().lastUndo?.();
    expect(api.reopenDelivery).toHaveBeenCalledWith("Bravo", expect.any(Number));
    await waitFor(() => expect(names()).toEqual(["Alpha", "Bravo", "Delta"]));
  },
);

test("a refused dismiss puts the row back where it was", async () => {
  api.dismissDelivery.mockRejectedValue(new Error("daemon said no"));
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Dismiss Bravo" }, { timeout: 5000 }));
  await waitFor(() => expect(api.dismissDelivery).toHaveBeenCalledWith("Bravo"));
  await waitFor(() => expect(names()).toEqual(["Alpha", "Bravo", "Delta"]));
  expect(api.reopenDelivery).not.toHaveBeenCalled();
});
