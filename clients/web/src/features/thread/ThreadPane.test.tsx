/* @vitest-environment jsdom */

import { QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { TooltipProvider } from "@/components/ui/tooltip";
import type { ThreadResponse } from "@/features/mailbox/types";
import type { ThreadModes } from "@/features/modes/membership";
import { createQueryClient } from "@/lib/queryClient";

import { threadContextKey, type ThreadContext } from "./context/api";
import { CONTEXT_GRACE_MS, ThreadPane } from "./ThreadPane";

vi.mock("@tanstack/react-router", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@tanstack/react-router")>()),
  Link: ({ children }: { children: ReactNode }) => <a href="/m/inbox">{children}</a>,
  useNavigate: () => vi.fn<() => void>(),
  useRouter: () => ({
    history: { location: { pathname: "/m/inbox/thread-1" } },
  }),
  useRouterState: ({ select }: { select: (state: unknown) => unknown }) =>
    select({ location: { pathname: "/m/inbox/thread-1", search: {} } }),
}));
vi.mock("@/features/llm/useLlmStatus", () => ({
  llmPolicyKey: () => "off",
  useLlmStatus: () => ({ enabled: false, data: undefined }),
}));
const bridge = vi.hoisted(() => ({
  apiFetch: vi.fn<(path: string) => Promise<unknown>>(),
}));
vi.mock("@/api/client", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/api/client")>()),
  ...(await import("@/test/bridge")).mockBridge(bridge.apiFetch),
}));

const BODY = "/api/v1/mail/threads/thread-1?limit=50";
const CONTEXT = "/api/v1/mail/threads/thread-1/context";
const MEMBERSHIP = "/api/v1/mail/modes/membership?thread_id=thread-1&limit=0";

async function settle(turns = 5): Promise<void> {
  await act(() => vi.advanceTimersByTimeAsync(0));
  if (turns > 1) await settle(turns - 1);
}

function holdReplies() {
  const held = new Map<string, (reply: unknown) => void>();
  bridge.apiFetch.mockImplementation((path) => new Promise((resolve) => held.set(path, resolve)));
  return {
    requested: () => [...held.keys()],
    release: async (path: string, reply: unknown) => {
      held.get(path)?.(reply);
      await settle();
    },
  };
}

const conversation: ThreadResponse = {
  thread: {
    account_id: "acct",
    id: "thread-1",
    latest_date: "2026-10-06T16:00:00Z",
    message_count: 1,
    participants: [],
    snippet: "",
    subject: "Contract renewal",
    unread_count: 0,
  },
  messages: [
    {
      id: "m1",
      kind: "message",
      account_id: "acct",
      thread_id: "thread-1",
      provider_id: "m1",
      sender: "Sam <sam@example.com>",
      subject: "Contract renewal",
      snippet: "",
      date: "2026-10-06T16:00:00Z",
      date_label: "",
      date_full: "",
      date_relative: "",
      unread: false,
      starred: false,
      has_attachments: false,
    },
  ],
  bodies: [{ message_id: "m1", text_plain: "The renewal terms are attached." }],
};

const owedContext: ThreadContext = {
  account_id: "acct",
  thread_id: "thread-1",
  owed_reply: { message_id: "m1", since: "2026-10-06T16:00:00Z" },
};

const todoMembership: ThreadModes = {
  account_id: "acct",
  thread_id: "thread-1",
  subject: "Contract renewal",
  in_inbox: true,
  modes: [
    {
      mode: "todo",
      name: "Todos",
      key: "g t",
      also_in: "Also in Todos",
      reason: "",
    },
  ],
};

function renderPane(queryClient = createQueryClient()) {
  return render(
    <QueryClientProvider client={queryClient}>
      <TooltipProvider>
        <ThreadPane threadId="thread-1" />
      </TooltipProvider>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.useFakeTimers();
  bridge.apiFetch.mockReset();
});

afterEach(() => {
  vi.useRealTimers();
});

describe("ThreadPane", () => {
  test("renders context inline on first paint when it arrives within the grace window", async () => {
    const replies = holdReplies();
    renderPane();
    await settle();

    expect(replies.requested()).toEqual(expect.arrayContaining([BODY, CONTEXT, MEMBERSHIP]));
    expect(screen.getByLabelText("Loading conversation")).toBeInTheDocument();

    await replies.release(BODY, conversation);
    expect(screen.queryByTestId("thread-message")).toBeNull();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(CONTEXT_GRACE_MS - 10);
    });
    await replies.release(CONTEXT, { context: owedContext });

    expect(screen.getByText(/The renewal terms are attached/)).toBeInTheDocument();
    const scroll = screen.getByTestId("thread-scroll");
    expect(within(scroll).getByTestId("thread-context")).toHaveTextContent("you owe a reply");
    expect(screen.queryByTestId("thread-context-chip")).toBeNull();

    await replies.release(MEMBERSHIP, { threads: [todoMembership] });
    const alsoIn = screen.getByTestId("also-in");
    expect(alsoIn).toHaveTextContent("Also in Todos");
    expect(alsoIn.closest("header")).not.toBeNull();
  });

  test("paints after the grace window and puts late context in a header chip without shifting messages", async () => {
    const replies = holdReplies();
    renderPane();
    await settle();

    await replies.release(BODY, conversation);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(CONTEXT_GRACE_MS);
    });

    expect(screen.queryByTestId("reader-skeleton")).toBeNull();
    expect(screen.getByText(/The renewal terms are attached/)).toBeInTheDocument();
    const message = screen.getByTestId("thread-message");
    const scroll = screen.getByTestId("thread-scroll");
    expect(within(scroll).queryByTestId("thread-context")).toBeNull();

    await replies.release(CONTEXT, { context: owedContext });
    await replies.release(MEMBERSHIP, { threads: [todoMembership] });

    expect(within(scroll).queryByTestId("thread-context")).toBeNull();
    expect(screen.getByTestId("thread-message")).toBe(message);

    const alsoIn = screen.getByTestId("also-in");
    expect(alsoIn).toHaveTextContent("Also in Todos");
    expect(alsoIn.closest("header")).not.toBeNull();

    const chip = screen.getByTestId("thread-context-chip");
    expect(chip).toHaveTextContent("Reply owed");
    expect(chip.closest("header")).not.toBeNull();

    fireEvent.click(chip);
    expect(screen.getByTestId("thread-context-popover")).toHaveTextContent("you owe a reply");
    expect(within(scroll).queryByTestId("thread-context")).toBeNull();
  });

  test("routes refetched context facts to the header chip when cached context was empty at mount", async () => {
    const replies = holdReplies();
    const queryClient = createQueryClient();
    queryClient.setQueryData(["thread", "thread-1", "page", ""], conversation);
    queryClient.setQueryData(threadContextKey("thread-1"), {
      account_id: "acct",
      thread_id: "thread-1",
    } satisfies ThreadContext);

    renderPane(queryClient);

    const scroll = screen.getByTestId("thread-scroll");
    expect(within(scroll).queryByTestId("thread-context")).toBeNull();

    await act(async () => {
      queryClient.setQueryData(threadContextKey("thread-1"), owedContext);
      await vi.advanceTimersByTimeAsync(0);
    });

    expect(within(scroll).queryByTestId("thread-context")).toBeNull();
    const chip = screen.getByTestId("thread-context-chip");
    expect(chip).toHaveTextContent("Reply owed");
    fireEvent.click(chip);
    expect(screen.getByTestId("thread-context-popover")).toHaveTextContent("you owe a reply");
    expect(replies.requested()).toEqual(expect.arrayContaining([MEMBERSHIP]));
  });

  test("paints a cached conversation immediately without waiting for uncached context", async () => {
    const replies = holdReplies();
    const queryClient = createQueryClient();
    queryClient.setQueryData(["thread", "thread-1", "page", ""], conversation);

    renderPane(queryClient);

    expect(screen.getByText(/The renewal terms are attached/)).toBeInTheDocument();
    expect(screen.queryByLabelText("Loading conversation")).toBeNull();

    await replies.release(CONTEXT, {
      context: { account_id: "acct", thread_id: "thread-1" },
    });
    expect(screen.queryByTestId("thread-context-chip")).toBeNull();
    expect(screen.queryByTestId("thread-context")).toBeNull();
  });

  test("labels a late context chip by open promises when no reply is owed", async () => {
    const replies = holdReplies();
    renderPane();
    await settle();

    await replies.release(BODY, conversation);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(CONTEXT_GRACE_MS);
    });

    await replies.release(CONTEXT, {
      context: {
        account_id: "acct",
        thread_id: "thread-1",
        promises: [
          {
            owner: "You",
            commitment: {
              id: "c1",
              account_id: "acct",
              thread_id: "thread-1",
              email: "sam@example.com",
              evidence_msg_id: "m1",
              direction: "yours",
              who_owes: "me@example.com",
              what: "send the redline",
              status: "open",
              extracted_at: "2026-10-06T16:00:00Z",
            },
          },
        ],
      } satisfies ThreadContext,
    });

    const chip = screen.getByTestId("thread-context-chip");
    expect(chip).toHaveTextContent("1 promise");
    fireEvent.click(chip);
    expect(screen.getByTestId("thread-context-popover")).toHaveTextContent("send the redline");
    expect(
      screen.getByRole("button", { name: /Mark done:.*send the redline/ }),
    ).toBeInTheDocument();
  });
});
