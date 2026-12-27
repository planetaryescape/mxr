import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import type { RecordLedger, RecordSubscriptions } from "./api";

const mocks = vi.hoisted(() => ({
  ledger: (() => {
    let current: RecordLedger | undefined;
    return {
      get current() {
        return current;
      },
      set current(value: RecordLedger | undefined) {
        current = value;
      },
    };
  })(),
  answer: { current: undefined as unknown },
  subscriptions: (() => {
    let current: RecordSubscriptions | undefined;
    return {
      get current() {
        return current;
      },
      set current(value: RecordSubscriptions | undefined) {
        current = value;
      },
    };
  })(),
  url: (() => {
    let search: Record<string, unknown> = {};
    const listeners = new Set<() => void>();
    return {
      get: () => search,
      replace: (patch: Record<string, unknown>) => {
        search = Object.fromEntries(
          Object.entries({ ...search, ...patch }).filter(([, value]) => value !== undefined),
        );
        for (const listener of listeners) listener();
      },
      subscribe: (listener: () => void) => {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
      reset: () => {
        search = {};
      },
    };
  })(),
  markChecked: vi.fn<() => void>(),
  markNotRecord: vi.fn<() => void>(),
  openMailDialog: vi.fn<() => void>(),
  toastInfo: vi.fn<() => void>(),
}));

vi.mock("@tanstack/react-router", async () => {
  const { useSyncExternalStore } = await import("react");
  return {
    useParams: () => ({}),
    useSearch: () => useSyncExternalStore(mocks.url.subscribe, mocks.url.get),
  };
});
vi.mock("@/hooks/useSearchParam", async () => {
  const { useSyncExternalStore } = await import("react");
  return {
    useReplaceSearch: () => mocks.url.replace,
    useSearchParam: (key: string) => [
      (useSyncExternalStore(mocks.url.subscribe, mocks.url.get)[key] as string | undefined) ?? null,
      (next: string | null) => mocks.url.replace({ [key]: next ?? undefined }),
    ],
  };
});
vi.mock("@/features/places/PlaceLayout", () => ({
  PlaceLayout: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));
vi.mock("@/components/ModeFrame", () => ({
  ModeFrame: ({ children }: { children: React.ReactNode }) => <div>{children}</div>,
  ModeHeader: ({ children }: { children: React.ReactNode }) => <header>{children}</header>,
}));
vi.mock("@/components/ui/resizable", () => ({
  ResizableHandle: () => null,
  ResizablePanel: ({ children }: { children: React.ReactNode }) => <div>{children}</div>,
  ResizablePanelGroup: ({ children }: { children: React.ReactNode }) => <div>{children}</div>,
}));
vi.mock("@/features/mailbox/readerNav", () => ({ useReaderNav: () => null }));
vi.mock("@/features/hints/useHint", () => ({
  useHint: () => ({ hint: undefined, dismiss: vi.fn<() => void>() }),
  useActiveHintDismiss: () => undefined,
}));
vi.mock("@/features/modes/api", () => ({ useModeGuide: () => ({ data: undefined }) }));
vi.mock("@/features/modes/membership", () => ({
  useThreadModesMap: () => ({ data: undefined }),
  otherModes: () => [],
}));
vi.mock("@/hooks/useDelayedPending", () => ({ useDelayedPending: () => "ready" }));
vi.mock("@/hooks/useMediaQuery", () => ({ SINGLE_PANE_QUERY: "", useMediaQuery: () => false }));
vi.mock("@/hooks/useSplitPane", () => ({
  useSplitPane: () => ({
    groupProps: {},
    otherPanelProps: {},
    handleProps: {},
    sidePanelProps: {},
  }),
}));
vi.mock("@/hooks/useShortcutScope", () => ({ useShortcutScope: vi.fn<() => void>() }));
vi.mock("@/features/archive/api", () => ({
  useAnswer: (question: string) => ({
    data: question ? mocks.answer.current : undefined,
    isFetching: false,
  }),
  useLedger: () => ({ data: mocks.ledger.current, isLoading: false, isError: false }),
  useRecord: () => ({ data: undefined }),
  useSubscriptions: () => ({ data: mocks.subscriptions.current }),
}));
vi.mock("@/features/archive/archiveVerbs", () => ({
  copyAmount: vi.fn<() => void>(),
  copyReference: vi.fn<() => void>(),
  copyText: vi.fn<() => void>(),
  markChecked: mocks.markChecked,
  markNotRecord: mocks.markNotRecord,
  openDocument: vi.fn<() => void>(),
}));
vi.mock("@/features/mail-actions/mailDialogStore", () => ({
  openMailDialog: mocks.openMailDialog,
}));
vi.mock("sonner", () => ({ toast: { info: mocks.toastInfo } }));
vi.mock("@/features/archive/FacetsPanel", () => ({ FacetsPanel: () => null }));
vi.mock("@/features/archive/RecordParts", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/features/archive/RecordParts")>()),
  AnswerCard: () => null,
  LedgerRow: ({ record }: { record: { title: string } }) => <li>{record.title}</li>,
  MatchesHeader: () => null,
  RecordCard: () => null,
}));

import { getController } from "@/lib/keys/controllers";
import { useUiPrefs } from "@/state/uiPrefsStore";

import { ArchiveRoute } from "./ArchiveRoute";
import { recordFixture, subscriptionsFixture } from "./testing";

const originalScrollIntoView = HTMLElement.prototype.scrollIntoView;

beforeEach(() => {
  HTMLElement.prototype.scrollIntoView = vi.fn<() => void>();
});

afterEach(() => {
  mocks.markChecked.mockReset();
  mocks.markNotRecord.mockReset();
  mocks.openMailDialog.mockReset();
  mocks.toastInfo.mockReset();
  mocks.url.reset();
  mocks.answer.current = undefined;
  act(() => useUiPrefs.setState({ accountScope: null }));
  HTMLElement.prototype.scrollIntoView = originalScrollIntoView;
});

const moment = (kind: string, label: string, record_id: string) => ({
  kind,
  label,
  record_id,
  group_id: null,
  at: "2026-12-20",
});

describe("Records actions while subscriptions are displayed", () => {
  test("record actions cannot mutate or export the hidden ledger selection", async () => {
    const hiddenRecord = recordFixture({ id: "hidden-ledger-record", title: "Hidden ledger row" });
    mocks.ledger.current = {
      header: "Records has one record",
      records: [hiddenRecord],
      months: [],
      matching: 1,
      total: 1,
      filter: {},
      facets: { checked: 0, has_pdf: 0, issuers: [], kinds: [], unchecked: 0, years: [] },
      coming_up: [],
    };
    mocks.subscriptions.current = subscriptionsFixture();

    render(<ArchiveRoute />);
    fireEvent.click(screen.getByRole("radio", { name: "Subscriptions" }));
    expect(mocks.url.get()).toEqual(expect.objectContaining({ section: "subscriptions" }));
    expect((await screen.findAllByTestId("subscription-row"))[0]).toHaveTextContent("Netflix");
    expect(screen.getByRole("radio", { name: "Subscriptions" })).toHaveAttribute(
      "aria-checked",
      "true",
    );

    await waitFor(() => expect(getController("archive")).toBeDefined());
    const controller = getController("archive");
    act(() => {
      controller?.edit?.();
      controller?.check?.();
      controller?.dismiss?.();
      controller?.makeTodo?.();
      controller?.export?.();
      controller?.prevYear?.();
      controller?.nextYear?.();
    });

    expect(mocks.markChecked).not.toHaveBeenCalled();
    expect(mocks.markNotRecord).not.toHaveBeenCalled();
    expect(mocks.openMailDialog).not.toHaveBeenCalled();
    expect(mocks.toastInfo).toHaveBeenCalledTimes(7);
    expect(mocks.toastInfo).toHaveBeenCalledWith(expect.stringContaining("Choose All"));
  });

  test("only what is still ahead is coming up", () => {
    const record = recordFixture({ id: "loaded-record", title: "Loaded record" });
    mocks.ledger.current = {
      header: "Records has one record",
      records: [record],
      months: [],
      matching: 1,
      total: 1,
      filter: {},
      facets: { checked: 0, has_pdf: 0, issuers: [], kinds: [], unchecked: 0, years: [] },
      coming_up: [moment("renewal", "The domain renews", "loaded-record")],
      recent: [
        moment("price_change", "Netflix went up", "loaded-record"),
        moment("missed_charge", "Spotify did not charge you", "not-loaded"),
      ],
    };

    render(<ArchiveRoute />);

    const ahead = within(screen.getByTestId("coming-up"));
    expect(ahead.getByRole("button", { name: "The domain renews" })).toBeVisible();
    expect(ahead.queryByText("Netflix went up")).not.toBeInTheDocument();
    const past = within(screen.getByTestId("recent-changes"));
    expect(past.getByRole("button", { name: "Netflix went up" })).toBeVisible();
    expect(past.getByText("Spotify did not charge you")).toBeVisible();
    expect(past.queryByRole("button", { name: "Spotify did not charge you" })).toBeNull();
  });
});

test("a new price sits under Recent changes, never under Coming up, and opens its subscription", async () => {
  mocks.ledger.current = {
    header: "Records has one record",
    records: [recordFixture()],
    months: [],
    matching: 1,
    total: 1,
    filter: {},
    facets: { checked: 0, has_pdf: 0, issuers: [], kinds: [], unchecked: 0, years: [] },
    coming_up: [],
    recent: [
      {
        kind: "price_change",
        label: "Netflix now costs £12.99",
        at: "2026-12-01T09:00:00Z",
        record_id: "rec_netflix",
        group_id: subscriptionsFixture().subscriptions[0]!.id,
      },
    ],
  };
  mocks.subscriptions.current = subscriptionsFixture();

  render(<ArchiveRoute />);
  expect(screen.queryByRole("region", { name: "Coming up" })).toBeNull();
  const recent = screen.getByRole("region", { name: "Recent changes" });
  fireEvent.click(within(recent).getByRole("button", { name: "Netflix now costs £12.99" }));
  expect((await screen.findAllByTestId("subscription-row"))[0]).toHaveTextContent("Netflix");
});
