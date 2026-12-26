/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { TooltipProvider } from "@/components/ui/tooltip";
import { act, fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { SearchResultsRoute } from "./SearchResultsRoute";
import { usePendingMailOps } from "@/features/mail-actions/pendingMailOps";
import type { MessageGroupView, MessageRowView } from "@/features/mailbox/types";
import { useMailboxPane } from "@/state/mailboxPaneStore";

const router = vi.hoisted(() => ({
  navigate: vi.fn<(options: unknown) => Promise<void>>(),
  search: { q: "invoice", mode: "lexical", sort: "relevance" } as {
    q?: string;
    mode?: "lexical" | "semantic" | "hybrid";
    sort?: "relevance" | "newest" | "oldest" | "verdict";
    scope?: "threads" | "messages" | "attachments" | "triage";
    groupBy?: "from" | "list" | "category";
    account?: string;
  },
}));

const searchApi = vi.hoisted(() => ({
  createSavedSearch: vi.fn<(input: unknown) => Promise<unknown>>(),
  fetchSavedSearches: vi.fn<() => Promise<unknown>>(),
  fetchSearch: vi.fn<(params: unknown, opts?: unknown) => Promise<unknown>>(),
  fetchSearchGroups: vi.fn<(params: unknown, opts?: unknown) => Promise<unknown>>(),
}));
const accountApi = vi.hoisted(() => ({ accounts: [] as Array<Record<string, unknown>> }));
const recoveryState = vi.hoisted(() => ({ restored: false }));

vi.mock("@tanstack/react-router", () => ({
  useNavigate: () => router.navigate,
  useSearch: () => router.search,
}));

vi.mock("./api", () => ({
  createSavedSearch: searchApi.createSavedSearch,
  fetchSavedSearches: searchApi.fetchSavedSearches,
  fetchSearch: searchApi.fetchSearch,
  fetchSearchGroups: searchApi.fetchSearchGroups,
  searchKey: (params: unknown) => ["search", params],
  searchGroupsKey: (params: unknown) => ["search-groups", params],
}));

vi.mock("@/features/accounts/api", () => ({
  fetchAccounts: () => Promise.resolve({ accounts: accountApi.accounts }),
}));

vi.mock("@/features/recovery/RecoveryNotice", () => ({
  isRestoredProfile: (
    recovery: { restore_pending: boolean; source_owner_stopped: boolean } | null,
  ) => Boolean(recovery && (recovery.restore_pending || recovery.source_owner_stopped)),
  useRecoveryStatus: () => ({
    data: recoveryState.restored ? { restore_pending: false, source_owner_stopped: true } : null,
    isSuccess: true,
    isError: false,
  }),
}));

vi.mock("@/features/mailbox/ListWithReader", () => ({
  ListWithReader: (props: {
    title: string;
    meta?: ReactNode | ((kept: number) => ReactNode);
    toolbar?: ReactNode;
    groups: MessageGroupView[];
    empty: ReactNode;
    hasMore?: boolean;
    onLoadMore?: () => void;
    onFilterKey?: () => void;
  }) => (
    <div>
      <h1>{props.title}</h1>
      <p>{typeof props.meta === "function" ? props.meta(0) : props.meta}</p>
      {props.toolbar}
      <button onClick={props.onFilterKey}>Run filter shortcut</button>
      {props.groups.length === 0 ? (
        props.empty
      ) : (
        <ul data-testid="mailbox-list">
          {props.groups
            .flatMap((group) => group.rows)
            .map((row) => (
              <li key={row.id}>{row.subject}</li>
            ))}
        </ul>
      )}
      {props.hasMore ? (
        <button type="button" onClick={props.onLoadMore}>
          Load more
        </button>
      ) : null}
    </div>
  ),
}));

vi.mock("sonner", () => ({
  toast: {
    error: vi.fn<(message: string, options?: unknown) => void>(),
    success: vi.fn<(message: string) => void>(),
  },
}));

const rows: MessageRowView[] = ["msg-1", "msg-2"].map((id, index) => ({
  id,
  kind: "thread",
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
  return render(
    <QueryClientProvider client={queryClient}>
      <TooltipProvider>{children}</TooltipProvider>
    </QueryClientProvider>,
  );
}

function lastSearchParams(): { sort?: string; limit?: number } {
  return (searchApi.fetchSearch.mock.lastCall?.[0] ?? {}) as { sort?: string; limit?: number };
}

describe("SearchResultsRoute", () => {
  beforeEach(() => {
    Object.defineProperty(Element.prototype, "scrollIntoView", {
      configurable: true,
      value: vi.fn<() => void>(),
    });
    accountApi.accounts = [];
    recoveryState.restored = false;
    router.search = { q: "invoice", mode: "lexical", sort: "relevance" };
    useMailboxPane.setState({
      activePane: "sidebar",
      sidebarIndex: 0,
      suppressNextReaderFocus: false,
    });
    searchApi.fetchSavedSearches.mockResolvedValue({ searches: [] });
    searchApi.fetchSearch.mockResolvedValue({
      scope: "threads",
      sort: "relevance",
      mode: "lexical",
      total: rows.length,
      has_more: false,
      groups: [{ id: "today", label: "Today", rows }],
    });
    searchApi.fetchSearchGroups.mockResolvedValue({
      query: "invoice",
      group_by: "from",
      total: rows.length,
      groups: [
        {
          key: "sender@example.com",
          label: "Sender <sender@example.com>",
          count: 2,
          unread: 1,
          oldest: 1_779_000_000,
          newest: 1_779_086_400,
        },
      ],
    });
  });

  afterEach(() => {
    vi.clearAllMocks();
    usePendingMailOps.setState({ ops: [] });
  });

  test("loads additional pages through offset pagination", async () => {
    const baseRow = rows[0] as MessageRowView;
    const nextRows: MessageRowView[] = [
      {
        ...baseRow,
        id: "msg-3",
        thread_id: "thread-3",
        provider_id: "provider-3",
        subject: "Subject 3",
      },
    ];
    searchApi.fetchSearch
      .mockResolvedValueOnce({
        scope: "threads",
        sort: "relevance",
        mode: "lexical",
        total: 2,
        has_more: true,
        next_offset: 100,
        groups: [{ id: "today", label: "Today", rows }],
      })
      .mockResolvedValueOnce({
        scope: "threads",
        sort: "relevance",
        mode: "lexical",
        total: 1,
        has_more: false,
        next_offset: null,
        groups: [{ id: "today", label: "Today", rows: nextRows }],
      });

    renderWithQueryClient(<SearchResultsRoute />);

    expect(await screen.findByText("Subject 1")).toBeVisible();
    expect(screen.getByText("2+ conversations")).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: /load more/i }));

    expect(await screen.findByText("Subject 3")).toBeVisible();
    expect(screen.getByText("3 conversations")).toBeVisible();
    expect(searchApi.fetchSearch).toHaveBeenLastCalledWith(
      expect.objectContaining({ offset: 100 }),
      expect.anything(),
    );
    expect(lastSearchParams().limit).toBeUndefined();
  });

  test("a pending trash hides the row; a pending archive doesn't", async () => {
    renderWithQueryClient(<SearchResultsRoute />);
    await screen.findByText("Subject 1");

    act(() => {
      usePendingMailOps.getState().add({
        id: "op-archive",
        action: "archive",
        messageIds: new Set(["msg-1"]),
      });
      usePendingMailOps.getState().add({
        id: "op-trash",
        action: "trash",
        messageIds: new Set(["msg-2"]),
      });
    });

    expect(screen.getByText("Subject 1")).toBeVisible();
    expect(screen.queryByText("Subject 2")).not.toBeInTheDocument();
  });

  test("no match for the words offers a search by meaning", async () => {
    searchApi.fetchSearch.mockResolvedValue({
      scope: "threads",
      sort: "relevance",
      mode: "lexical",
      total: 0,
      has_more: false,
      groups: [],
    });
    renderWithQueryClient(<SearchResultsRoute />);

    fireEvent.click(await screen.findByRole("button", { name: "Search by meaning too" }));

    expect(router.navigate).toHaveBeenCalledWith({
      to: "/search",
      search: expect.objectContaining({ q: "invoice", mode: "hybrid" }),
    });
  });

  test("a search for a name after from: offers the name as words", async () => {
    router.search = { ...router.search, q: "from:samir" };
    searchApi.fetchSearch.mockResolvedValue({
      scope: "threads",
      sort: "relevance",
      mode: "lexical",
      total: 0,
      has_more: false,
      groups: [],
    });
    renderWithQueryClient(<SearchResultsRoute />);

    fireEvent.click(await screen.findByRole("button", { name: "Search for samir" }));

    expect(router.navigate).toHaveBeenCalledWith({
      to: "/search",
      search: expect.objectContaining({ q: "samir" }),
    });
  });

  test("trashing every result says nothing is left, not that the words are wrong", async () => {
    router.search = { ...router.search, q: "from:ada" };
    renderWithQueryClient(<SearchResultsRoute />);
    await screen.findByText("Subject 1");

    act(() => {
      usePendingMailOps.getState().add({
        id: "op-trash-all",
        action: "trash",
        messageIds: new Set(["msg-1", "msg-2"]),
      });
    });

    expect(await screen.findByText("Nothing left in this search")).toBeVisible();
    expect(screen.queryByText("No matches")).not.toBeInTheDocument();
  });
});
