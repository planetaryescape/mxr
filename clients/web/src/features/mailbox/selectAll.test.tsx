/* @vitest-environment jsdom */
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useRef, useState, type ReactElement } from "react";
import { beforeEach, expect, test, vi } from "vitest";

import { MailboxList, SELECT_ALL_LIMIT } from "./MailboxList";
import type { LoadedPage } from "./useMailboxQuery";
import type { MessageRowView } from "./types";
import { TooltipProvider } from "@/components/ui/tooltip";
import { ConfirmDialog } from "@/features/mail-actions/dialogs/ConfirmDialog";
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

const mutations = vi.hoisted(() => ({
  performMailAction: vi.fn<(action: string, ids: string[]) => Promise<{ ok: boolean }>>(),
}));
vi.mock("@/features/mail-actions/mailMutations", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/features/mail-actions/mailMutations")>()),
  ...mutations,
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
  message_ids: [`msg-${n}`, `reply-${n}`],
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
  mutations.performMailAction.mockReset().mockResolvedValue({ ok: true });
  act(() => {
    useSelection.setState({ scope: null, ids: new Set(), lastClickedId: null });
    useMailDialogs.setState({ dialog: null });
  });
});

test("Select all is on show before anything is ticked, and takes every result", async () => {
  show(<Results pageSize={100} total={340} />);
  pick(/Select all/);
  await waitFor(() => expect(screen.getByRole("status").textContent).toBe("All 340 selected"));
  expect(screen.getByRole("checkbox", { name: "Select all" })).toBeChecked();
});

test("archiving or marking the lot as read shows the full count first", async () => {
  show(<Results pageSize={100} total={340} />);
  pick(/Select all/);
  await waitFor(() => expect(screen.getByRole("status").textContent).toBe("All 340 selected"));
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
  pick(/Select all shown/);
  expect(screen.getByRole("status").textContent).toBe("All 100 shown selected");
});

test("Clear selection brings Select all back", () => {
  show(<Results pageSize={5} total={5} />);
  pick(/Select all/);
  pick("Clear selection");
  expect(screen.getByRole("button", { name: /Select all/ })).toBeTruthy();
});

function List({ rows }: { rows: MessageRowView[] }) {
  return (
    <TooltipProvider>
      <MailboxList
        groups={[{ id: "all", label: "Results", rows }]}
        scopeKey="search|receipt"
        label="receipt"
        empty={null}
        selectAllLabel="Select all results"
        onOpenRow={() => undefined}
      />
    </TooltipProvider>
  );
}

test("Archive takes exactly the mail it named, whatever arrives or leaves in between", () => {
  const view = render(<List rows={rowsUpTo(4)} />);
  pick(/Select all results/);

  const [, second, third, fourth] = rowsUpTo(4);
  view.rerender(<List rows={[row(99), second!, third!, fourth!]} />);
  expect(screen.getByRole("status").textContent).toBe("3 selected");
  pick("Archive");
  const dialog = useMailDialogs.getState().dialog;
  if (dialog) throw new Error("three conversations need no question");
  const named = ["msg-1", "reply-1", "msg-2", "reply-2", "msg-3", "reply-3"];
  expect(mutations.performMailAction).toHaveBeenCalledExactlyOnceWith(
    "archive",
    named,
    expect.anything(),
  );
});

test("what the question names is what changes, even if the list moves while it is open", () => {
  const view = render(<List rows={rowsUpTo(30)} />);
  pick(/Select all results/);
  pick("Archive");
  const dialog = useMailDialogs.getState().dialog;
  if (dialog?.kind !== "confirm") throw new Error("a large change asks first");
  const named = dialog.target.messageIds;
  expect(dialog.target.conversations).toBe(30);
  expect(named).toHaveLength(60);

  view.rerender(<List rows={[row(99), { ...row(0), message_ids: ["msg-0", "late"] }]} />);
  act(() => dialog.onConfirm());
  expect(mutations.performMailAction).toHaveBeenCalledExactlyOnceWith(
    "archive",
    named,
    expect.anything(),
  );
});

test("one search result with several messages changes all of them, and the question counts them", () => {
  const messages = Array.from({ length: 21 }, (_, index) => `long-${index}`);
  render(<List rows={[{ ...row(1), message_ids: messages }]} />);
  pick(/Select all results/);
  pick("Archive");
  const dialog = useMailDialogs.getState().dialog;
  if (dialog?.kind !== "confirm") throw new Error("a large change asks first");
  expect(dialog.target.conversations).toBe(1);
  render(
    <ConfirmDialog
      target={dialog.target}
      action={dialog.action}
      onConfirm={dialog.onConfirm}
      onClose={() => undefined}
    />,
  );
  expect(screen.getByRole("alertdialog").textContent).toContain("Archive 1 conversation?");
  expect(screen.getByRole("alertdialog").textContent).toContain("21 messages will change");
  fireEvent.click(screen.getByRole("button", { name: "Archive" }));
  expect(mutations.performMailAction).toHaveBeenCalledExactlyOnceWith(
    "archive",
    messages,
    expect.anything(),
  );
});
