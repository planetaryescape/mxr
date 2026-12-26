/* @vitest-environment jsdom */

import { QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useState, type ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { TooltipProvider } from "@/components/ui/tooltip";
import { performMailAction } from "@/features/mail-actions/mailMutations";
import { useComposeUi } from "@/features/compose/composeUiStore";
import { MailboxList } from "@/features/mailbox/MailboxList";
import { ReaderNavContext, type ReaderNav } from "@/features/mailbox/readerNav";
import type { MutationResponse, ThreadResponse } from "@/features/mailbox/types";
import { getRegistry, snapshotActionContext } from "@/lib/actions";
import { installKeyDispatcher } from "@/lib/keys/dispatcher";
import { createQueryClient } from "@/lib/queryClient";
import { useMailboxPane } from "@/state/mailboxPaneStore";

import { ThreadReader } from "./ThreadReader";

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
const mailbox = vi.hoisted(() => ({
  fetchThread: vi.fn<(id: string, page?: unknown) => Promise<ThreadResponse>>(),
  markReadMessages: vi.fn<(ids: string[], read: boolean) => Promise<MutationResponse>>(),
}));
const archiveMessages = vi.hoisted(() => vi.fn<() => Promise<MutationResponse>>());
vi.mock("@/features/mail-actions/archiveRecovery", () => ({
  archiveMessagesRecoverably: archiveMessages,
  retainedArchive: () => undefined,
}));
vi.mock("@/features/mailbox/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/features/mailbox/api")>()),
  ...mailbox,
}));

const thread: ThreadResponse = {
  thread: {
    account_id: "acct",
    id: "thread-1",
    latest_date: "2026-10-06T16:00:00Z",
    message_count: 0,
    participants: [],
    snippet: "",
    subject: "Contract renewal",
    unread_count: 0,
  },
  messages: [],
  bodies: [],
};

beforeEach(() => {
  vi.spyOn(globalThis, "fetch").mockImplementation(async () => new Response(null, { status: 404 }));
});

afterEach(() => {
  vi.mocked(fetch).mockRestore();
  act(() => useMailboxPane.getState().setActivePane("mailbox"));
});

function row(id: string): ThreadResponse["messages"][number] {
  return {
    id,
    kind: "message",
    account_id: "acct",
    thread_id: "thread-1",
    provider_id: id,
    sender: "Sam <sam@example.com>",
    subject: "Contract renewal",
    snippet: id,
    date: "2026-10-06T16:00:00Z",
    date_label: "",
    date_full: "",
    date_relative: "",
    unread: false,
    starred: false,
    has_attachments: false,
  };
}

describe("ThreadReader", () => {
  test("prepends an earlier page without moving the reader or losing a message", async () => {
    const page: ThreadResponse = {
      thread: { ...thread.thread, message_ids: ["m0", "m1", "m2"] },
      messages: [row("m1"), row("m2")],
      bodies: [],
      total_messages: 3,
      has_earlier: true,
      earlier_before: "m1",
    };
    Element.prototype.scrollIntoView = vi.fn<() => void>();
    let resolveEarlier: ((value: ThreadResponse) => void) | undefined;
    mailbox.fetchThread.mockReturnValue(
      new Promise((resolve) => {
        resolveEarlier = resolve;
      }),
    );
    render(
      <QueryClientProvider client={createQueryClient()}>
        <TooltipProvider>
          <ThreadReader data={page} />
        </TooltipProvider>
      </QueryClientProvider>,
    );

    const scroll = screen.getByTestId("thread-scroll");
    let height = 1000;
    Object.defineProperty(scroll, "scrollHeight", {
      configurable: true,
      get: () => height,
    });
    scroll.scrollTop = 100;

    fireEvent.click(screen.getByTestId("thread-load-earlier"));
    expect(mailbox.fetchThread).toHaveBeenCalledWith("thread-1", {
      before: "m1",
      limit: 50,
    });

    height = 1300;
    await act(async () => {
      resolveEarlier?.({
        thread: page.thread,
        messages: [row("m0")],
        bodies: [],
        total_messages: 3,
        has_earlier: false,
      });
    });

    await waitFor(() =>
      expect(screen.getAllByTestId("thread-message").map((node) => node.dataset.messageId)).toEqual(
        ["m0", "m1", "m2"],
      ),
    );
    await waitFor(() => expect(scroll.scrollTop).toBe(400));
    expect(screen.queryByTestId("thread-load-earlier")).toBeNull();
  });
});

describe("ThreadReader auto-read", () => {
  const first = unreadThread("thread-1", "m1");
  const readFirst: ThreadResponse = {
    ...first,
    thread: { ...first.thread, unread_count: 0 },
    messages: first.messages.map((message) => ({ ...message, unread: false })),
  };
  const next = unreadThread("thread-2", "m2");
  const success: MutationResponse = {
    ok: true,
    result: { requested: 1, succeeded: 1, skipped: 0, failed: 0 },
  };

  function unreadThread(threadId: string, messageId: string): ThreadResponse {
    return {
      ...thread,
      thread: {
        ...thread.thread,
        id: threadId,
        message_count: 1,
        message_ids: [messageId],
        unread_count: 1,
      },
      messages: [{ ...row(messageId), thread_id: threadId, unread: true }],
    };
  }

  function renderSplitPane(initial = first) {
    const queryClient = createQueryClient();
    const groups = [
      {
        id: "today",
        label: "Today",
        rows: [
          {
            ...row("m1"),
            kind: "thread" as const,
            message_ids: ["m1"],
            unread: initial.thread.unread_count > 0,
          },
        ],
      },
    ];
    const page = (data: ThreadResponse) => (
      <QueryClientProvider client={queryClient}>
        <TooltipProvider>
          <MailboxList
            groups={groups}
            scopeKey="inbox"
            onOpenRow={() => {}}
            empty={null}
            label="Inbox"
          />
          <ThreadReader key={data.thread.id} data={data} />
        </TooltipProvider>
      </QueryClientProvider>
    );
    const view = render(page(initial));
    return { showThread: (data: ThreadResponse) => view.rerender(page(data)) };
  }

  test("keeps a newly arrived message unread after an explicit change and pane switch", async () => {
    vi.useFakeTimers();
    mailbox.markReadMessages.mockReset().mockResolvedValue(success);
    try {
      useMailboxPane.getState().setActivePane("mailbox");
      const { showThread } = renderSplitPane(readFirst);
      const arrival = {
        ...row("new"),
        thread_id: readFirst.thread.id,
        unread: false,
      };
      const updated = {
        ...readFirst,
        thread: {
          ...readFirst.thread,
          message_count: 2,
          message_ids: ["m1", arrival.id],
        },
        messages: [...readFirst.messages, arrival],
      };
      showThread(updated);
      await act(async () => {
        await performMailAction("unread", [arrival.id]);
      });
      showThread({
        ...updated,
        thread: { ...updated.thread, unread_count: 1 },
        messages: [...readFirst.messages, { ...arrival, unread: true }],
      });
      act(() => useMailboxPane.getState().setActivePane("reader"));
      await act(() => vi.advanceTimersByTimeAsync(2_000));
      expect(mailbox.markReadMessages.mock.calls).toEqual([[[arrival.id], false]]);
    } finally {
      vi.useRealTimers();
    }
  });

  test.each([
    {
      pane: "mailbox",
      key: "I",
      read: true,
      settleEarly: false,
      startsRead: false,
    },
    {
      pane: "mailbox",
      key: "U",
      read: false,
      settleEarly: false,
      startsRead: false,
    },
    {
      pane: "reader",
      key: "I",
      read: true,
      settleEarly: false,
      startsRead: false,
    },
    {
      pane: "reader",
      key: "U",
      read: false,
      settleEarly: false,
      startsRead: false,
    },
    {
      pane: "mailbox",
      key: "U",
      read: false,
      settleEarly: true,
      startsRead: false,
    },
    {
      pane: "mailbox",
      key: "U",
      read: false,
      settleEarly: true,
      startsRead: true,
    },
    {
      pane: "reader",
      key: "U",
      read: false,
      settleEarly: true,
      startsRead: true,
    },
  ] as const)(
    "runs only the explicit $key from $pane (early reply: $settleEarly, starts read: $startsRead)",
    async ({ pane, key, read, settleEarly, startsRead }) => {
      vi.useFakeTimers();
      mailbox.markReadMessages.mockReset();
      mailbox.markReadMessages.mockResolvedValue(success);
      let finishMutation: (() => void) | undefined;
      mailbox.markReadMessages.mockReturnValueOnce(
        new Promise((resolve) => {
          finishMutation = () => resolve(success);
        }),
      );
      const uninstall = installKeyDispatcher(window, {
        registry: getRegistry(),
        context: snapshotActionContext,
        mac: false,
      });
      try {
        useMailboxPane.getState().setActivePane(pane);
        const { showThread } = renderSplitPane(startsRead ? readFirst : first);
        await act(async () => {
          fireEvent.keyDown(document.activeElement ?? document.body, {
            key,
            shiftKey: true,
          });
        });
        expect(mailbox.markReadMessages.mock.calls).toEqual([[["m1"], read]]);

        if (settleEarly) await act(async () => finishMutation?.());
        if (startsRead) {
          showThread(first);
          act(() =>
            useMailboxPane.getState().setActivePane(pane === "mailbox" ? "reader" : "mailbox"),
          );
        }
        await act(() => vi.advanceTimersByTimeAsync(2_000));
        if (!settleEarly) await act(async () => finishMutation?.());
        expect(mailbox.markReadMessages.mock.calls).toEqual([[["m1"], read]]);

        act(() => useMailboxPane.getState().setActivePane("mailbox"));
        showThread(next);
        await act(async () => {
          fireEvent.keyDown(document.activeElement ?? document.body, {
            key: "U",
            shiftKey: true,
          });
        });
        await act(() => vi.advanceTimersByTimeAsync(2_000));
        expect(mailbox.markReadMessages.mock.calls).toEqual([
          [["m1"], read],
          [["m1"], false],
          [["m2"], true],
        ]);
      } finally {
        finishMutation?.();
        uninstall();
        vi.useRealTimers();
      }
    },
  );
});

describe("Archive in the reader", () => {
  const data: ThreadResponse = {
    ...thread,
    thread: { ...thread.thread, message_count: 1, message_ids: ["m1"] },
    messages: [row("m1")],
  };
  const done: MutationResponse = {
    ok: true,
    result: { requested: 1, succeeded: 1, skipped: 0, failed: 0 },
  };

  function ListedReader({ nav }: { nav: ReaderNav }) {
    const [client] = useState(createQueryClient);
    return (
      <QueryClientProvider client={client}>
        <TooltipProvider>
          <ReaderNavContext.Provider value={nav}>
            <ThreadReader data={data} />
          </ReaderNavContext.Provider>
        </TooltipProvider>
      </QueryClientProvider>
    );
  }

  async function archive(beforeAnswer: () => void) {
    let answer: (() => void) | undefined;
    archiveMessages.mockReset().mockReturnValue(
      new Promise((resolve) => {
        answer = () => resolve(done);
      }),
    );
    const open = vi.fn<ReaderNav["open"]>();
    const nav: ReaderNav = {
      threadIds: () => ["thread-1", "thread-2"],
      open,
      close: vi.fn<ReaderNav["close"]>(),
      isListed: () => true,
    };
    const uninstall = installKeyDispatcher(window, {
      registry: getRegistry(),
      context: snapshotActionContext,
      mac: false,
    });
    try {
      act(() => useMailboxPane.getState().setActivePane("reader"));
      render(<ListedReader nav={nav} />);
      fireEvent.keyDown(document.body, { key: "e" });
      beforeAnswer();
      await act(() => new Promise((resolve) => setTimeout(resolve, 20)));
      const early = open.mock.calls.length;
      await act(async () => answer?.());
      await act(() => new Promise((resolve) => setTimeout(resolve, 20)));
      return { early, moves: open.mock.calls };
    } finally {
      uninstall();
    }
  }

  afterEach(() => act(() => useComposeUi.setState({ intent: null })));

  test("opens the next email before mxr answers", async () => {
    const { early, moves } = await archive(() => undefined);
    expect(early).toBe(1);
    expect(moves[0]?.[0]).toBe("thread-2");
  });

  test("stays while a letter is open in it, also after mxr answers", async () => {
    const { moves } = await archive(() =>
      act(() =>
        useComposeUi.setState({
          intent: { key: "reply", title: "Reply", kind: "reply", messageId: "m1" },
          surface: "inline",
        }),
      ),
    );
    expect(archiveMessages).toHaveBeenCalledOnce();
    expect(moves).toEqual([]);
  });
});
