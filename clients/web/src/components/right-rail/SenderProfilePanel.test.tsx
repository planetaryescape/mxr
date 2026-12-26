/* @vitest-environment jsdom */
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { beforeEach, expect, test, vi } from "vitest";

import { SenderProfilePanel } from "./SenderProfilePanel";

const http = vi.hoisted(() => ({ send: vi.fn<(path: string) => Promise<unknown>>() }));
vi.mock("@/api/client", async (original) => ({
  ...(await original<typeof import("@/api/client")>()),
  ...(await import("@/test/bridge")).mockBridge(http.send),
}));
vi.mock("@tanstack/react-router", async (original) => ({
  ...(await original<typeof import("@tanstack/react-router")>()),
  Link: ({ children, params }: { children: ReactNode; params: { threadId: string } }) => (
    <a href={`/m/archive/${params.threadId}`}>{children}</a>
  ),
}));

const payload = {
  profile: {
    account_id: "account",
    email: "maya@example.com",
    display_name: "Maya Chen",
    first_seen_at: "2026-01-05T09:00:00Z",
    last_seen_at: "2026-10-27T09:00:00Z",
    total_inbound: 12,
    total_outbound: 5,
    replied_count: 4,
    is_list_sender: false,
    open_thread_count: 1,
    recent_messages: [
      {
        message_id: "message-1",
        thread_id: "thread-1",
        subject: "Lease renewal",
        snippet: "The new terms are attached.",
        from_email: "maya@example.com",
        date: "2026-10-27T09:00:00Z",
        direction: "inbound",
        has_attachments: true,
      },
    ],
    relationship: {
      open_commitments: [
        { id: "promise-1", direction: "yours", who_owes: "me", what: "Send the signed lease" },
      ],
    },
  },
};

function show(props: Partial<Parameters<typeof SenderProfilePanel>[0]> = {}) {
  render(
    <QueryClientProvider client={new QueryClient()}>
      <SenderProfilePanel payload={payload} {...props} />
    </QueryClientProvider>,
  );
}

const headings = (level: number) =>
  screen.queryAllByRole("heading", { level }).map((heading) => heading.textContent);

beforeEach(() => {
  http.send.mockReset().mockResolvedValue({});
});

test("the panel beside an email names the person and nests its sections below", () => {
  show();
  expect(headings(3)).toEqual(["Maya Chen"]);
  expect(headings(4)).toEqual(["Promises1", "Your mail with them", "Recent emails"]);
  expect(screen.getByRole("link", { name: /Lease renewal/ }).getAttribute("href")).toBe(
    "/m/archive/thread-1",
  );
});

test("on its own page the sections sit directly under the page title", () => {
  show({ page: true });
  expect(headings(2)).toEqual(["Promises1", "Your mail with them", "Recent emails"]);
  expect(headings(3)).toEqual([]);
});

test("Done closes the promise and then reads the sender again", async () => {
  const onResolved = vi.fn<() => Promise<unknown>>().mockResolvedValue(undefined);
  show({ onResolved });
  fireEvent.click(screen.getByRole("button", { name: "Done: Send the signed lease" }));
  await waitFor(() => expect(onResolved).toHaveBeenCalledOnce());
  expect(http.send.mock.calls[0]?.[0]).toContain("promise-1");
});

test("an address with no history says new mail can take a moment", () => {
  show({ payload: { profile: null } });
  expect(screen.getByText(/^No history for this address yet/)).toBeTruthy();
});
