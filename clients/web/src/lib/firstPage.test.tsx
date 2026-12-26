import { QueryClientProvider, useQuery } from "@tanstack/react-query";
import { renderHook, waitFor } from "@testing-library/react";
import { beforeEach, expect, test, vi } from "vitest";
import type { ReactNode } from "react";

import { threadPageQuery } from "@/features/mailbox/api";
import { useMailboxQuery } from "@/features/mailbox/useMailboxQuery";
import { INBOX_FALLBACK } from "@/features/mailbox/lenses";
import { useNowQuery } from "@/features/now/api";
import { createQueryClient } from "@/lib/queryClient";
import { useUiPrefs } from "@/state/uiPrefsStore";
import { readFirstPage } from "./firstPage";

const asked: string[] = [];

beforeEach(() => {
  localStorage.setItem("mxr.bridgeToken", "test-token");
  useUiPrefs.setState({ home: "now", accountScope: null, listMode: "threads" });
  asked.length = 0;
  vi.stubGlobal("fetch", async (input: RequestInfo | URL) => {
    const url = new URL(input instanceof Request ? input.url : String(input), location.origin);
    asked.push(url.pathname);
    return Response.json(
      url.pathname.endsWith("/now")
        ? { now: { header: "Now" } }
        : { mailbox: { groups: [], has_more: false, next_offset: null } },
    );
  });
});

function client() {
  const queryClient = createQueryClient({ persistOfflineCache: false });
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
  );
  return { queryClient, wrapper };
}

test("Now uses the answer that was asked for before the page was drawn", async () => {
  const { queryClient, wrapper } = client();
  void readFirstPage(queryClient, "/");
  const { result } = renderHook(() => useNowQuery(), { wrapper });
  await waitFor(() => expect(result.current.isSuccess).toBe(true));
  expect(asked).toEqual(["/api/v1/mail/now"]);
});

test("Inbox uses the answer that was asked for before the page was drawn", async () => {
  const { queryClient, wrapper } = client();
  void readFirstPage(queryClient, "/m/inbox");
  const { result } = renderHook(() => useMailboxQuery(INBOX_FALLBACK), { wrapper });
  await waitFor(() => expect(result.current.query.isSuccess).toBe(true));
  expect(asked).toEqual(["/api/v1/mail/mailbox"]);
});

test("an opened email is asked for with its list before the page is drawn", async () => {
  const { queryClient, wrapper } = client();
  void readFirstPage(queryClient, "/m/inbox/thread-1");
  const { result } = renderHook(() => useQuery(threadPageQuery("thread-1")), { wrapper });
  await waitFor(() => expect(result.current.isSuccess).toBe(true));
  expect(asked.toSorted()).toEqual([
    "/api/v1/mail/mailbox",
    "/api/v1/mail/threads/thread-1",
    "/api/v1/mail/threads/thread-1/context",
  ]);
});

test("a page that does not start with a list asks for nothing early", () => {
  const { queryClient } = client();
  void readFirstPage(queryClient, "/settings");
  expect(asked).toEqual([]);
});
