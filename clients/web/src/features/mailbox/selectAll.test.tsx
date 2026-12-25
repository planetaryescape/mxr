/* @vitest-environment jsdom */
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useRef, useState, type ReactElement } from "react";
import { beforeEach, expect, test, vi } from "vitest";

import { MailboxList, SELECT_ALL_LIMIT, type LoadedPage } from "./MailboxList";
import type { MessageRowView } from "./types";
import { TooltipProvider } from "@/components/ui/tooltip";
import { useMailDialogs } from "@/features/mail-actions/mailDialogStore";
import { useSelection } from "@/state/selectionStore";

vi.mock("@tanstack/react-virtual", () => ({
  useVirtualizer: () => ({
    getVirtualItems: () => [],
    getTotalSize: () => 0,
    measure: () => undefined,
    measureElement: () => undefined,
    scrollToIndex: () => undefined,
  }),
}));

const row = (n: number): MessageRowView => ({
  id: `msg-${n}`,
  kind: "thread",
  thread_id: `thread-${n}`,
  provider_id: "",
  sender: `Sender ${n}`,
  subject: `Subject ${n}`,
  snippet: "",
  date: "2026-05-11T10:00:00Z",
  date_label: "",
  date_full: "",
  date_relative: "",
  unread: true,
  starred: false,
  has_attachments: false,
  message_ids: [`msg-${n}`],
});

const rowsUpTo = (count: number) => Array.from({ length: count }, (_, index) => row(index));

function Results({
  pageSize,
  total,
  failAfter = Infinity,
  filtering = false,
}: {
  pageSize: number;
  total: number;
  failAfter?: number;
  filtering?: boolean;
}) {
  const [loaded, setLoaded] = useState(Math.min(pageSize, total));
  const reached = useRef(loaded);
  const loadMore = async (): Promise<LoadedPage> => {
    await new Promise((resolve) => setTimeout(resolve));
    if (reached.current >= failAfter) return { failed: true, hasMore: true };
    reached.current = Math.min(total, reached.current + pageSize);
    setLoaded(reached.current);
    return { failed: false, hasMore: reached.current < total };
  };
  return (
    <MailboxList
      groups={[{ id: "all", label: "Results", rows: rowsUpTo(loaded) }]}
      scopeKey="search|receipt"
      label="receipt"
      empty={null}
      hasMore={loaded < total}
      onLoadMore={loadMore}
      filtering={filtering}
      onOpenRow={() => undefined}
    />
  );
}

const show = (list: ReactElement) => render(<TooltipProvider>{list}</TooltipProvider>);
const pick = (name: string | RegExp) => fireEvent.click(screen.getByRole("button", { name }));

beforeEach(() => {
  act(() => {
    useSelection.setState({ scope: null, ids: new Set(), lastClickedId: null });
    useMailDialogs.setState({ dialog: null });
  });
});

test("Select all is on show before anything is ticked, and takes every result", async () => {
  show(<Results pageSize={100} total={340} />);
  pick(/Select all/);
  await waitFor(() => expect(screen.getByRole("status").textContent).toBe("340 selected"));
  expect(screen.getByRole("checkbox", { name: "Select all" })).toBeChecked();
});

test("archiving or marking the lot as read shows the full count first", async () => {
  show(<Results pageSize={100} total={340} />);
  pick(/Select all/);
  await waitFor(() => expect(screen.getByRole("status").textContent).toBe("340 selected"));
  pick("Mark as read");
  expect(useMailDialogs.getState().dialog).toMatchObject({
    kind: "confirm",
    action: "read",
    target: { conversations: 340 },
  });
  pick("Archive");
  expect(useMailDialogs.getState().dialog).toMatchObject({ action: "archive" });
});

test("a page that will not load leaves a true count, not a claim of all", async () => {
  show(<Results pageSize={100} total={340} failAfter={200} />);
  pick(/Select all/);
  await waitFor(() => expect(screen.getByRole("status").textContent).toBe("200 selected"));
  expect(screen.getByRole("checkbox", { name: "Select all" })).toBePartiallyChecked();
});

test("one selection stops at the limit", async () => {
  show(<Results pageSize={400} total={SELECT_ALL_LIMIT + 500} />);
  pick(/Select all/);
  await waitFor(() => expect(screen.getByRole("status").textContent).toBe("1,000 selected"));
});

test("a filtered list selects only what the filter shows", () => {
  show(<Results pageSize={100} total={340} filtering />);
  pick(/Select all/);
  expect(screen.getByRole("status").textContent).toBe("100 selected");
});

test("Clear selection brings Select all back", () => {
  show(<Results pageSize={5} total={5} />);
  pick(/Select all/);
  pick("Clear selection");
  expect(screen.getByRole("button", { name: /Select all/ })).toBeTruthy();
});
