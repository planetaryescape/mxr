/* @vitest-environment jsdom */

import { QueryClientProvider } from "@tanstack/react-query";
import { act, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { describe, expect, test, vi } from "vitest";

import { TooltipProvider } from "@/components/ui/tooltip";
import type { ThreadResponse } from "@/features/mailbox/types";
import type { ThreadModes } from "@/features/modes/membership";
import { createQueryClient } from "@/lib/queryClient";

import type { ThreadContext } from "./context/api";
import { ThreadPane } from "./ThreadPane";

vi.mock("@tanstack/react-router", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@tanstack/react-router")>()),
  Link: ({ children }: { children: ReactNode }) => <a href="/m/inbox">{children}</a>,
  useNavigate: () => vi.fn<() => void>(),
  useRouterState: ({ select }: { select: (state: unknown) => unknown }) =>
    select({ location: { pathname: "/m/inbox/thread-1", search: {} } }),
}));
vi.mock("@/features/llm/useLlmStatus", () => ({
  llmPolicyKey: () => "off",
  useLlmStatus: () => ({ enabled: false, data: undefined }),
}));
const bridge = vi.hoisted(() => ({ apiFetch: vi.fn<(path: string) => Promise<unknown>>() }));
vi.mock("@/api/client", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/api/client")>()),
  apiFetch: bridge.apiFetch,
}));

const BODY = "/api/v1/mail/threads/thread-1?limit=50";
const CONTEXT = "/api/v1/mail/threads/thread-1/context";
const MEMBERSHIP = "/api/v1/mail/modes/membership?thread_id=thread-1&limit=0";

function holdReplies() {
  const held = new Map<string, (reply: unknown) => void>();
  bridge.apiFetch.mockImplementation((path) => new Promise((resolve) => held.set(path, resolve)));
  return {
    requested: () => [...held.keys()],
    release: (path: string, reply: unknown) => act(async () => held.get(path)?.(reply)),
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

describe("ThreadPane", () => {
  test("paints the message while context and mode membership are still outstanding", async () => {
    const replies = holdReplies();
    render(
      <QueryClientProvider client={createQueryClient()}>
        <TooltipProvider>
          <ThreadPane threadId="thread-1" />
        </TooltipProvider>
      </QueryClientProvider>,
    );

    expect(replies.requested()).toEqual(expect.arrayContaining([BODY, CONTEXT, MEMBERSHIP]));
    expect(screen.getByLabelText("Loading conversation")).toBeInTheDocument();

    await replies.release(BODY, conversation);
    expect(await screen.findByText(/The renewal terms are attached/)).toBeInTheDocument();
    const message = screen.getByTestId("thread-message");

    const context: ThreadContext = {
      account_id: "acct",
      thread_id: "thread-1",
      owed_reply: { message_id: "m1", since: "2026-10-06T16:00:00Z" },
    };
    const membership: ThreadModes = {
      account_id: "acct",
      thread_id: "thread-1",
      subject: "Contract renewal",
      in_inbox: true,
      modes: [{ mode: "todo", name: "To do", key: "g t", also_in: "Also in To do", reason: "" }],
    };
    await replies.release(CONTEXT, { context });
    await replies.release(MEMBERSHIP, { threads: [membership] });

    expect(await screen.findByTestId("thread-context")).toHaveTextContent("you owe a reply");
    expect(await screen.findByTestId("also-in")).toHaveTextContent("Also in To do");
    expect(screen.getByTestId("thread-message")).toBe(message);
  });
});
