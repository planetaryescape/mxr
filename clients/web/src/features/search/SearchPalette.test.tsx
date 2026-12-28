/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { SearchPalette } from "./SearchPalette";
import type { MessageRowView } from "@/features/mailbox/types";
import { useModals } from "@/state/modalStore";

const router = vi.hoisted(() => ({
  navigate: vi.fn<(options: unknown) => Promise<void>>(),
  params: {} as { threadId?: string },
}));

const api = vi.hoisted(() => ({
  fetchSearch: vi.fn<(params: unknown, opts?: unknown) => Promise<unknown>>(),
}));

vi.mock("@tanstack/react-router", () => ({
  useNavigate: () => router.navigate,
  useParams: ({ select }: { select: (params: { threadId?: string }) => unknown }) =>
    select(router.params),
}));

vi.mock("@/features/search/api", () => ({
  fetchSearch: api.fetchSearch,
}));

const rows: MessageRowView[] = ["msg-1", "msg-2"].map((id, index) => ({
  id,
  kind: "message",
  thread_id: `thread-${index + 1}`,
  provider_id: `provider-${index + 1}`,
  sender: `Sender ${index + 1}`,
  subject: `Subject ${index + 1}`,
  snippet: "Snippet",
  date: "2026-05-11T10:00:00Z",
  date_label: "May 11",
  date_full: "May 11, 2026, 10:00 AM",
  date_relative: "now",
  unread: false,
  starred: false,
  has_attachments: false,
}));

function renderWithQueryClient(children: ReactNode) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  return render(<QueryClientProvider client={queryClient}>{children}</QueryClientProvider>);
}

describe("SearchPalette", () => {
  beforeEach(() => {
    useModals.setState({ searchPaletteOpen: true });
    api.fetchSearch.mockResolvedValue({
      scope: "messages",
      sort: "relevance",
      mode: "lexical",
      total: rows.length,
      has_more: false,
      groups: [{ id: "today", label: "Today", rows }],
    });
  });

  afterEach(() => {
    vi.clearAllMocks();
    useModals.setState({ searchPaletteOpen: false, searchPaletteText: null });
    router.params = {};
  });

  test("a search for selected text leaves out the email it was selected in", async () => {
    router.params = { threadId: "thread-1" };
    useModals.getState().openSearchPalette("invoice");
    renderWithQueryClient(<SearchPalette />);

    expect(await screen.findByRole("option", { name: /Subject 2/ })).toBeTruthy();
    expect(screen.queryByRole("option", { name: /Subject 1/ })).toBeNull();
  });

  test("a typed search still lists the email that is open", async () => {
    router.params = { threadId: "thread-1" };
    renderWithQueryClient(<SearchPalette />);
    const input = await screen.findByRole("combobox", { name: "Search mail" });
    fireEvent.change(input, { target: { value: "invoice" } });

    expect(await screen.findByRole("option", { name: /Subject 1/ })).toBeTruthy();
  });

  test("a mouse that rests where the results appear does not choose one", async () => {
    renderWithQueryClient(<SearchPalette />);
    const input = await screen.findByRole("combobox", { name: "Search mail" });
    fireEvent.change(input, { target: { value: "invoice" } });
    const first = await screen.findByRole("option", { name: /Subject 1/ });

    fireEvent.mouseMove(first, { screenX: 300, screenY: 300 });
    fireEvent.mouseMove(first, { screenX: 300, screenY: 300 });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(router.navigate).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ to: "/search" }),
    );
  });

  test("a mouse that moves over a result chooses it", async () => {
    renderWithQueryClient(<SearchPalette />);
    const input = await screen.findByRole("combobox", { name: "Search mail" });
    fireEvent.change(input, { target: { value: "invoice" } });
    const second = await screen.findByRole("option", { name: /Subject 2/ });

    fireEvent.mouseMove(second, { screenX: 300, screenY: 300 });
    fireEvent.mouseMove(second, { screenX: 304, screenY: 301 });
    expect(second).toHaveAttribute("aria-selected", "true");
  });

  test("opens the selected modal result with arrow keys", async () => {
    renderWithQueryClient(<SearchPalette />);

    const input = await screen.findByRole("combobox", { name: "Search mail" });
    fireEvent.change(input, { target: { value: "invoice" } });

    expect(await screen.findByText("Subject 1")).toBeVisible();
    fireEvent.keyDown(input, { key: "ArrowDown" });
    fireEvent.keyDown(input, { key: "Enter" });

    expect(router.navigate).toHaveBeenCalledWith({
      to: "/m/$mailbox/$threadId",
      params: { mailbox: "inbox", threadId: "thread-1" },
    });
  });

  test("clicking an Undo button inside a toast keeps the search palette open", async () => {
    renderWithQueryClient(
      <>
        <SearchPalette />
        <div data-sonner-toaster="">
          <button type="button">Undo</button>
        </div>
      </>,
    );

    const input = await screen.findByRole("combobox", { name: "Search mail" });
    const undoButton = screen.getByText("Undo");
    fireEvent.pointerDown(undoButton);
    fireEvent.click(undoButton);

    expect(useModals.getState().searchPaletteOpen).toBe(true);
    expect(input).toBeVisible();
  });

  test("clicking a toast while search is open does not select all search input text", async () => {
    renderWithQueryClient(
      <>
        <SearchPalette />
        <div data-sonner-toaster="">
          <div tabIndex={0}>Starred</div>
        </div>
      </>,
    );

    const input = (await screen.findByRole("combobox", {
      name: "Search mail",
    })) as HTMLInputElement;
    fireEvent.change(input, { target: { value: "budget" } });
    input.focus();
    input.setSelectionRange(6, 6);

    const toastItem = screen.getByText("Starred");
    fireEvent.blur(input, { relatedTarget: toastItem });
    fireEvent.focusIn(toastItem);
    await Promise.resolve();

    expect(document.activeElement).toBe(input);
    expect(input.selectionStart).toBe(6);
    expect(input.selectionEnd).toBe(6);
  });
});
