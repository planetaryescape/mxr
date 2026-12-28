import { rowName } from "@/features/mail-actions/undoNotice";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useNavigate } from "@tanstack/react-router";
import { toast } from "sonner";

import { BulkActionBar } from "./BulkActionBar";
import { MailboxRow, type RowAction, type RowQuickAction } from "./MailboxRow";
import type { LoadedPage } from "./useMailboxQuery";
import { rowKey } from "./rowKey";
import type { MessageGroupView, MessageRowView } from "./types";
import { ModeChipReason, ModeChipScope } from "@/features/arrivals/ModeChip";
import { requestRowGists, useGistEpoch } from "@/features/gists/rowGists";
import { openMailDialog } from "@/features/mail-actions/mailDialogStore";
import { performMailAction } from "@/features/mail-actions/mailMutations";
import { createMailVerbs, toggleStar, type MailVerbHooks } from "@/features/mail-actions/mailVerbs";
import { rowMessageIds } from "@/features/mail-actions/pendingMailOps";
import { targetFromRows, type MailTarget } from "@/features/mail-actions/target";
import { SwipeLayer, useRowSwipe, type SwipeLayerHandle } from "@/features/swipe/RowSwipe";
import type { SwipeMap } from "@/features/swipe/swipeRules";
import { useAdvanceOnRemoval } from "@/hooks/useAdvanceOnRemoval";
import { useShortcutScope } from "@/hooks/useShortcutScope";
import { notePointerUse } from "@/lib/actions/keyHints";
import { useScopeController } from "@/lib/keys/controllers";
import { useMailboxPane } from "@/state/mailboxPaneStore";
import { useSelection } from "@/state/selectionStore";
import { cn } from "@/lib/utils";
import { useUiPrefs } from "@/state/uiPrefsStore";
import { useUndo } from "@/state/undoStore";
import type { LampVia } from "@/components/Row";
import { stripKeys } from "@/lib/actions/definition";
import { usePageKeys } from "@/state/pageKeysStore";

export interface MailboxListProps {
  groups: readonly MessageGroupView[];
  scopeKey: string;
  activeThreadId?: string;
  previewOnFocus?: boolean;
  onOpenRow: (row: MessageRowView, options: { focusReader: boolean }) => void;
  onCloseThread?: () => void;
  hasMore?: boolean;
  onFilter?: () => void;
  loadingMore?: boolean;
  onLoadMore?: () => Promise<LoadedPage>;
  onViewChange?: (rows: readonly MessageRowView[]) => void;
  filtering?: boolean;
  readOnly?: boolean;
  rowAction?: RowAction;
  onRowActionKey?: () => void;
  queueLabel?: string;
  empty: ReactNode;
  label: string;
  renderRow?: (row: MessageRowView, state: RowRenderState) => ReactNode;
  airyHeaders?: boolean;
  interceptVerb?: MailVerbHooks["intercept"];
  swipeActions?: (row: MessageRowView) => SwipeMap;
  rowGists?: boolean;
  modeChips?: boolean;
  inboxMark?: boolean;
  sentLens?: boolean;
  neverArchives?: boolean;
  selectAllLabel?: string;
}

export interface RowRenderState {
  domId: string;
  focused: boolean;
  open: boolean;
  selected: boolean;
  position: number;
  setSize: number;
  onOpen: (row: MessageRowView) => void;
}

export type FlatItem =
  | { kind: "header"; id: string; group: MessageGroupView }
  | { kind: "row"; row: MessageRowView };

const DEFAULT_SWIPE: SwipeMap = { right: "archive", rightLong: "trash", left: "snooze" };

const QUICK_ACTION_IDS: Record<RowQuickAction, (row: MessageRowView) => string> = {
  archive: () => "mail.archive",
  trash: () => "mail.trash",
  toggleRead: (row) => (row.unread ? "mail.mark-read" : "mail.mark-unread"),
  toggleStar: () => "mail.star",
  snooze: () => "mail.snooze",
};

function flatten(groups: readonly MessageGroupView[]): FlatItem[] {
  const items: FlatItem[] = [];
  for (const group of groups) {
    items.push({ kind: "header", id: `header-${group.id}`, group });
    for (const row of group.rows) items.push({ kind: "row", row });
  }
  return items;
}

function domId(row: MessageRowView): string {
  return `mail-row-${rowKey(row)}`;
}

const ROW_ESTIMATE = { compact: 44, regular: 52, comfortable: 60 } as const;

export const SELECT_ALL_LIMIT = 1_000;
const LIMIT_LABEL = SELECT_ALL_LIMIT.toLocaleString();

const GIST_LOOKAHEAD = 10;
const GIST_REQUEST_DELAY_MS = 150;

export function gistOrder(
  flat: readonly FlatItem[],
  visible: { startIndex: number; endIndex: number },
  overscanStart: number,
  lookahead = GIST_LOOKAHEAD,
): string[] {
  const ids: string[] = [];
  const take = (index: number) => {
    const item = flat[index];
    if (item?.kind === "row") ids.push(item.row.thread_id);
  };
  const last = Math.min(flat.length - 1, visible.endIndex + lookahead);
  for (let index = visible.startIndex; index <= last; index += 1) take(index);
  for (let index = visible.startIndex - 1; index >= overscanStart; index -= 1) take(index);
  return ids;
}

export function MailboxList({
  groups,
  scopeKey,
  activeThreadId,
  previewOnFocus = false,
  onOpenRow,
  onCloseThread,
  hasMore = false,
  onFilter,
  loadingMore = false,
  onLoadMore,
  onViewChange,
  filtering = false,
  readOnly = false,
  rowAction,
  onRowActionKey,
  queueLabel,
  empty,
  label,
  renderRow,
  airyHeaders = false,
  interceptVerb,
  swipeActions,
  rowGists = false,
  modeChips = false,
  inboxMark = false,
  sentLens = false,
  neverArchives = false,
  selectAllLabel,
}: MailboxListProps) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const density = useUiPrefs((s) => s.density);
  const setListMode = useUiPrefs((s) => s.setListMode);
  const listMode = useUiPrefs((s) => s.listMode);
  const activePane = useMailboxPane((s) => s.activePane);
  const setActivePane = useMailboxPane((s) => s.setActivePane);
  const selectedIds = useSelection((s) => s.ids);
  const setSelectionScope = useSelection((s) => s.setScope);
  const [focusedId, setFocusedId] = useState<string | null>(null);
  const lastIndexRef = useRef(0);
  const viaRef = useRef<LampVia>("key");
  const [visualAnchor, setVisualAnchor] = useState<string | null>(null);

  const flat = useMemo(() => flatten(groups), [groups]);
  const rows = useMemo(
    () => flat.flatMap((item) => (item.kind === "row" ? [item.row] : [])),
    [flat],
  );
  const rowIndexById = useMemo(
    () => new Map(rows.map((row, index) => [rowKey(row), index])),
    [rows],
  );
  const flatIndexById = useMemo(() => {
    const map = new Map<string, number>();
    flat.forEach((item, index) => {
      if (item.kind === "row") map.set(rowKey(item.row), index);
    });
    return map;
  }, [flat]);

  const [gathering, setGathering] = useState(false);
  const [lastTaken, setLastTaken] = useState<string | null>(null);
  const gatherRun = useRef(0);
  const gatherScope = useRef(scopeKey);
  const takenAt = useRef(0);
  const stopGathering = useCallback(() => {
    gatherRun.current += 1;
    setGathering(false);
  }, []);

  useEffect(() => {
    setSelectionScope(scopeKey);
    setVisualAnchor(null);
    setLastTaken(null);
    return stopGathering;
  }, [scopeKey, setSelectionScope, stopGathering]);

  useEffect(() => {
    if (!filtering) useSelection.getState().keepOnly(rowIndexById);
  }, [filtering, rowIndexById]);

  const moreToSelect = hasMore && !filtering;
  const taken = lastTaken === null || filtering ? 0 : (rowIndexById.get(lastTaken) ?? -1) + 1;
  const batchStart = taken < rows.length || moreToSelect ? taken : 0;
  const batchEnd = batchStart + SELECT_ALL_LIMIT;
  const nextCount = moreToSelect
    ? SELECT_ALL_LIMIT
    : Math.min(SELECT_ALL_LIMIT, rows.length - batchStart);
  const oneSelectionIsEnough = !moreToSelect && rows.length <= batchEnd;
  const loadRest = async (run: number): Promise<void> => {
    const page = await onLoadMore?.();
    if (!page || run !== gatherRun.current) return;
    if (page.failed) {
      stopGathering();
      toast.error("Couldn't select everything", {
        description: "Only the mail that loaded is selected. Try Select all again.",
      });
      return;
    }
    if (page.hasMore) await loadRest(run);
  };
  const selectAll = () => {
    if (gathering) return;
    scrollRef.current?.focus({ preventScroll: true });
    if (oneSelectionIsEnough) {
      useSelection.getState().selectMany(rows.slice(batchStart).map(rowKey));
      if (batchStart > 0) showRow(rows[batchStart]);
      setLastTaken(null);
      return;
    }
    gatherRun.current += 1;
    gatherScope.current = scopeKey;
    setGathering(true);
    if (rows.length < batchEnd) void loadRest(gatherRun.current);
  };
  const clearSelection = () => {
    stopGathering();
    if (useUndo.getState().lastUndoAt < takenAt.current) setLastTaken(null);
    useSelection.getState().clear();
    scrollRef.current?.focus({ preventScroll: true });
  };

  const openIsNotListed = useMemo(
    () => activeThreadId !== undefined && !rows.some((row) => row.thread_id === activeThreadId),
    [activeThreadId, rows],
  );
  const placedFor = useRef<string | undefined>(undefined);
  useLayoutEffect(() => {
    if (rows.length === 0 || placedFor.current === activeThreadId) return;
    placedFor.current = activeThreadId;
    if (openIsNotListed) setFocusedId(null);
  }, [activeThreadId, openIsNotListed, rows.length]);

  const focusedIndex = (() => {
    if (rows.length === 0) return -1;
    const index = focusedId ? rowIndexById.get(focusedId) : undefined;
    if (index !== undefined) return index;
    if (openIsNotListed) return -1;
    return Math.min(lastIndexRef.current, rows.length - 1);
  })();
  const focusedRow = focusedIndex >= 0 ? rows[focusedIndex] : undefined;
  useLayoutEffect(() => {
    if (focusedIndex >= 0) lastIndexRef.current = focusedIndex;
    if (focusedRow && rowKey(focusedRow) !== focusedId) setFocusedId(rowKey(focusedRow));
  }, [focusedId, focusedIndex, focusedRow]);

  const focusedThreadId = focusedRow?.thread_id;
  useLayoutEffect(() => {
    if (!activeThreadId || focusedThreadId === activeThreadId) return;
    const row = rows.find((item) => item.thread_id === activeThreadId);
    if (row) setFocusedId(rowKey(row));
  }, [activeThreadId, focusedThreadId, rows]);

  const getItemKey = useCallback(
    (index: number) => {
      const item = flat[index];
      return item ? (item.kind === "header" ? item.id : rowKey(item.row)) : index;
    },
    [flat],
  );
  const estimateSize = useCallback(
    (index: number) =>
      flat[index]?.kind === "header" ? (airyHeaders ? 40 : 30) : ROW_ESTIMATE[density],
    [airyHeaders, density, flat],
  );
  const virtualizer = useVirtualizer({
    count: flat.length,
    getScrollElement: () => scrollRef.current,
    estimateSize,
    overscan: 12,
    getItemKey,
  });
  const virtualItems = virtualizer.getVirtualItems();
  const focusedRowDrawn =
    focusedRow !== undefined &&
    virtualItems.some(({ index }) => {
      const item = flat[index];
      return item?.kind === "row" && rowKey(item.row) === rowKey(focusedRow);
    });

  useEffect(() => {
    virtualizer.measure();
  }, [density, virtualizer]);

  const visibleStart = virtualizer.range?.startIndex ?? 0;
  const visibleEnd = virtualizer.range?.endIndex ?? -1;
  const overscanStart = virtualItems[0]?.index ?? 0;
  const gistEpoch = useGistEpoch();
  useEffect(() => {
    if (!rowGists || visibleEnd < 0) return;
    const handle = window.setTimeout(() => {
      void requestRowGists(
        gistOrder(flat, { startIndex: visibleStart, endIndex: visibleEnd }, overscanStart),
      );
    }, GIST_REQUEST_DELAY_MS);
    return () => window.clearTimeout(handle);
  }, [flat, gistEpoch, overscanStart, rowGists, visibleEnd, visibleStart]);

  const chipIds = useMemo(
    () =>
      modeChips
        ? flat
            .slice(overscanStart, Math.max(overscanStart, visibleEnd) + 1)
            .flatMap((item) => (item.kind === "row" ? [item.row.id] : []))
        : [],
    [flat, modeChips, overscanStart, visibleEnd],
  );

  useEffect(() => {
    const last = virtualItems.at(-1);
    if (!last || !hasMore || loadingMore || !onLoadMore) return;
    if (last.index >= flat.length - 10) void onLoadMore();
  }, [flat.length, hasMore, loadingMore, onLoadMore, virtualItems]);

  useEffect(() => {
    if (!onViewChange || visibleEnd < 0) return;
    onViewChange(
      flat
        .slice(visibleStart, visibleEnd + 1)
        .flatMap((item) => (item.kind === "row" ? [item.row] : [])),
    );
  }, [flat, onViewChange, visibleEnd, visibleStart]);

  const focusedDomIdRef = useRef<string | null>(null);
  focusedDomIdRef.current = focusedRow ? domId(focusedRow) : null;
  const anchorRef = useRef<{ id: string; top: number } | null>(null);
  const captureAnchor = useCallback(() => {
    const list = scrollRef.current;
    const id = focusedDomIdRef.current;
    const row = id ? document.getElementById(id) : null;
    anchorRef.current =
      list && id && row
        ? { id, top: row.getBoundingClientRect().top - list.getBoundingClientRect().top }
        : null;
  }, []);
  useEffect(() => {
    requestAnimationFrame(captureAnchor);
  }, [captureAnchor, focusedId]);
  useEffect(() => {
    const list = scrollRef.current;
    if (!list || typeof ResizeObserver === "undefined") return;
    let width = list.clientWidth;
    let settling = 0;
    const observer = new ResizeObserver(() => {
      if (list.clientWidth === width) return;
      width = list.clientWidth;
      const anchor = anchorRef.current;
      if (!anchor) return;
      cancelAnimationFrame(settling);
      let frames = 0;
      const settle = () => {
        const row = document.getElementById(anchor.id);
        if (row) {
          const top = row.getBoundingClientRect().top - list.getBoundingClientRect().top;
          list.scrollTop += top - anchor.top;
        }
        frames += 1;
        if (frames < 6) {
          settling = requestAnimationFrame(settle);
        } else {
          settling = 0;
          anchorRef.current = anchor;
        }
      };
      settling = requestAnimationFrame(settle);
    });
    const onScroll = () => {
      if (!settling) captureAnchor();
    };
    observer.observe(list);
    list.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      cancelAnimationFrame(settling);
      observer.disconnect();
      list.removeEventListener("scroll", onScroll);
    };
  }, [captureAnchor]);

  const scrollToRow = useCallback(
    (row: MessageRowView | undefined, align: "auto" | "start" | "center" | "end" = "auto") => {
      const index = row ? flatIndexById.get(rowKey(row)) : undefined;
      if (index !== undefined) virtualizer.scrollToIndex(index, { align });
    },
    [flatIndexById, virtualizer],
  );

  const broughtIntoView = useRef<string | undefined>(undefined);
  useEffect(() => {
    if (broughtIntoView.current === activeThreadId || rows.length === 0) return;
    broughtIntoView.current = activeThreadId;
    scrollToRow(rows.find((row) => row.thread_id === activeThreadId));
  }, [activeThreadId, rows, scrollToRow]);

  const showRow = (row: MessageRowView | undefined) => {
    if (!row) return;
    setFocusedId(rowKey(row));
    scrollToRow(row, "start");
  };
  const showRowRef = useRef(showRow);
  showRowRef.current = showRow;

  useEffect(() => {
    if (!gathering || gatherScope.current !== scopeKey) return;
    const batch = rows.slice(batchStart, batchEnd).map(rowKey);
    useSelection.getState().selectMany(batch);
    const finished = oneSelectionIsEnough || rows.length >= batchEnd;
    if (finished && batchStart > 0) showRowRef.current(rows[batchStart]);
    if (oneSelectionIsEnough) {
      setLastTaken(null);
      stopGathering();
    } else if (rows.length >= batchEnd) {
      toast.info(`Selected the ${batchStart === 0 ? "first" : "next"} ${LIMIT_LABEL}`, {
        description: "Finish with these, then select again for the rest.",
      });
      setLastTaken(batch.at(-1) ?? null);
      takenAt.current = Date.now();
      stopGathering();
    }
  }, [batchEnd, gathering, oneSelectionIsEnough, rows, batchStart, scopeKey, stopGathering]);

  const rowIds = useMemo(() => rows.map(rowKey), [rows]);
  useAdvanceOnRemoval({
    ids: rowIds,
    selectedId: focusedId,
    onAdvance: (next) => {
      viaRef.current = "key";
      setFocusedId(next);
      const index = rowIndexById.get(next);
      if (index !== undefined) scrollToRow(rows[index]);
    },
    onEmpty: () => setFocusedId(null),
  });

  const listFocused = activePane === "mailbox";
  useShortcutScope("list", listFocused);

  useEffect(() => {
    if (!listFocused) return;
    const active = document.activeElement;
    if (
      active &&
      active !== document.body &&
      active.closest("input, textarea, [contenteditable=true], [role=dialog]")
    ) {
      return;
    }
    scrollRef.current?.focus({ preventScroll: true });
  }, [listFocused]);

  const moveTo = useCallback(
    (index: number, align: "auto" | "start" | "center" | "end" = "auto") => {
      if (rows.length === 0) return;
      const next = rows[Math.max(0, Math.min(rows.length - 1, index))];
      if (!next) return;
      viaRef.current = "key";
      setFocusedId(rowKey(next));
      scrollToRow(next, align);
      if (visualAnchor) {
        const a = rowIndexById.get(visualAnchor) ?? rowIndexById.get(rowKey(next)) ?? 0;
        const b = rowIndexById.get(rowKey(next)) ?? 0;
        const [start, end] = a < b ? [a, b] : [b, a];
        useSelection.getState().selectMany(rows.slice(start, end + 1).map(rowKey));
      }
      if (previewOnFocus && next.thread_id !== activeThreadId) {
        onOpenRow(next, { focusReader: false });
      }
    },
    [activeThreadId, onOpenRow, previewOnFocus, rowIndexById, rows, scrollToRow, visualAnchor],
  );

  const pageSize = () => {
    const height = scrollRef.current?.clientHeight ?? 600;
    return Math.max(1, Math.floor(height / 2 / ROW_ESTIMATE[density]));
  };

  const viewportIndex = (where: "top" | "middle") => {
    const scrollTop = scrollRef.current?.scrollTop ?? 0;
    const height = scrollRef.current?.clientHeight ?? 0;
    const target = where === "top" ? scrollTop + 4 : scrollTop + height / 2;
    const item = virtualItems.find((virtual) => virtual.start + virtual.size >= target);
    for (let index = item?.index ?? 0; index < flat.length; index += 1) {
      const candidate = flat[index];
      if (candidate?.kind === "row") return rowIndexById.get(rowKey(candidate.row)) ?? 0;
    }
    return 0;
  };

  const selectedRows = () => {
    const ids = useSelection.getState().ids;
    return rows.filter((row) => ids.has(rowKey(row)));
  };

  const getTarget = (): MailTarget | null => {
    if (readOnly) return null;
    if (gathering) {
      toast.info("Still selecting", { id: "still-selecting", description: "Press Esc to stop." });
      return null;
    }
    const selected = selectedRows();
    if (selected.length > 0) return targetFromRows(selected, "list");
    return focusedRow ? targetFromRows([focusedRow], "list") : null;
  };

  const selectWhere = (predicate: (row: MessageRowView) => boolean) => {
    stopGathering();
    useSelection.getState().selectMany(rows.filter(predicate).map(rowKey));
  };

  const composeSurface = (target: MailTarget) =>
    target.threadId && target.threadId === activeThreadId ? "inline" : "overlay";

  const verbs = createMailVerbs({
    getTarget,
    composeSurface,
    afterLeave: () => setVisualAnchor(null),
    intercept: interceptVerb,
  });

  usePageKeys(
    rows.length === 0
      ? stripKeys("empty")
      : readOnly
        ? stripKeys("list.read-only", rowAction ? [] : ["list.row-action"])
        : stripKeys("list", neverArchives ? ["mail.archive"] : []),
  );

  useScopeController("list", {
    ...(readOnly ? {} : verbs),
    down: () => moveTo(focusedIndex + 1),
    up: () => moveTo(focusedIndex - 1),
    top: () => moveTo(0, "start"),
    bottom: () => moveTo(rows.length - 1, "end"),
    pageDown: () => moveTo(focusedIndex + pageSize()),
    pageUp: () => moveTo(focusedIndex - pageSize()),
    viewportTop: () => moveTo(viewportIndex("top")),
    viewportMiddle: () => moveTo(viewportIndex("middle")),
    open: () => focusedRow && onOpenRow(focusedRow, { focusReader: true }),
    ...(rowAction
      ? { rowAction: () => focusedRow && rowAction.run(focusedRow) }
      : onRowActionKey
        ? { rowAction: onRowActionKey }
        : {}),
    ...(onFilter ? { filter: onFilter } : {}),
    escape: () => {
      if (visualAnchor) {
        setVisualAnchor(null);
        return;
      }
      if (gathering || useSelection.getState().ids.size > 0) {
        clearSelection();
        return;
      }
      onCloseThread?.();
    },
    ...(readOnly
      ? {}
      : {
          toggleSelect: () => {
            if (!focusedRow) return;
            stopGathering();
            useSelection.getState().toggle(rowKey(focusedRow));
            moveTo(focusedIndex + 1);
          },
          visual: () => {
            if (!focusedRow) return;
            if (visualAnchor) {
              setVisualAnchor(null);
              return;
            }
            setVisualAnchor(rowKey(focusedRow));
            useSelection
              .getState()
              .selectMany([...useSelection.getState().ids, rowKey(focusedRow)]);
            toast.info("Visual mode: j/k extend, Esc to leave", {
              id: "visual-mode",
              duration: 2500,
            });
          },
          selectAll,
          selectNone: clearSelection,
          selectRead: () => selectWhere((row) => !row.unread),
          selectUnread: () => selectWhere((row) => row.unread),
          selectStarred: () => selectWhere((row) => row.starred),
          toggleThreads: () => setListMode(listMode === "threads" ? "messages" : "threads"),
          ...(queueLabel
            ? {
                route: () => {
                  const target = getTarget();
                  if (!target) return;
                  openMailDialog({ kind: "move", target, route: { fromQueueLabel: queueLabel } });
                },
              }
            : {}),
        }),
  });

  const onQuickAction = useCallback((row: MessageRowView, action: RowQuickAction) => {
    const ids = rowMessageIds(row);
    notePointerUse(QUICK_ACTION_IDS[action](row));
    switch (action) {
      case "archive":
        void performMailAction("archive", ids, { name: rowName(row) });
        break;
      case "trash":
        void performMailAction("trash", ids, { name: rowName(row) });
        break;
      case "toggleRead":
        void performMailAction(row.unread ? "read" : "unread", ids, { name: rowName(row) });
        break;
      case "toggleStar":
        toggleStar(targetFromRows([row], "list"));
        break;
      case "snooze":
        openMailDialog({ kind: "snooze", target: targetFromRows([row], "list") });
        break;
    }
  }, []);

  const rowsRef = useRef({ rows, rowIndexById });
  useLayoutEffect(() => {
    rowsRef.current = { rows, rowIndexById };
  }, [rowIndexById, rows]);
  const swipeLayerRef = useRef<SwipeLayerHandle>(null);
  useRowSwipe(
    scrollRef,
    {
      rowSelector: '[role="option"]',
      layer: swipeLayerRef,
      resolve: (element) => {
        if (readOnly) return null;
        const { rows: current, rowIndexById: indexById } = rowsRef.current;
        const index = indexById.get(element.id.replace(/^mail-row-/, ""));
        const row = index === undefined ? undefined : current[index];
        if (!row) return null;
        return {
          actions: swipeActions?.(row) ?? DEFAULT_SWIPE,
          commit: (action) => {
            const rowVerbs = createMailVerbs({
              getTarget: () => targetFromRows([row], "list"),
              composeSurface,
              intercept: interceptVerb,
            });
            if (action === "archive" || action === "done") rowVerbs.archive?.();
            else if (action === "trash") rowVerbs.trash?.();
            else if (action === "snooze") rowVerbs.snooze?.();
          },
        };
      },
    },
    rows.length > 0,
  );

  const onToggleSelection = useCallback(
    (row: MessageRowView, shift: boolean) => {
      stopGathering();
      const selection = useSelection.getState();
      const { rows: current, rowIndexById: indexById } = rowsRef.current;
      if (shift && selection.lastClickedId) {
        const a = indexById.get(selection.lastClickedId);
        const b = indexById.get(rowKey(row));
        if (a !== undefined && b !== undefined) {
          const [start, end] = a < b ? [a, b] : [b, a];
          selection.selectRange(current.slice(start, end + 1).map(rowKey));
          return;
        }
      }
      selection.toggle(rowKey(row));
    },
    [stopGathering],
  );

  const handleOpen = useCallback(
    (row: MessageRowView) => {
      viaRef.current = "pointer";
      setFocusedId(rowKey(row));
      setActivePane("mailbox");
      onOpenRow(row, { focusReader: false });
    },
    [onOpenRow, setActivePane],
  );

  if (rows.length === 0) return <>{empty}</>;

  const selecting = selectedIds.size > 0;

  return (
    <div className="@container relative flex min-h-0 flex-1 flex-col">
      {readOnly ? null : (
        <BulkActionBar
          rows={rows}
          getTarget={getTarget}
          intercept={interceptVerb}
          hasMore={moreToSelect}
          gathering={gathering}
          filtering={filtering}
          selectAllLabel={
            batchStart > 0 ? `Select the next ${nextCount.toLocaleString()}` : selectAllLabel
          }
          onSelectAll={selectAll}
          onClear={clearSelection}
        />
      )}
      <div
        ref={scrollRef}
        role="listbox"
        aria-label={label}
        aria-multiselectable={!readOnly}
        aria-activedescendant={focusedRow && focusedRowDrawn ? domId(focusedRow) : undefined}
        tabIndex={0}
        className="@container/list min-h-0 flex-1 overflow-y-auto outline-none [touch-action:pan-y_pinch-zoom]"
        data-active-pane={listFocused ? "true" : undefined}
        data-testid="mailbox-list"
        onFocus={() => setActivePane("mailbox")}
        onMouseDown={() => setActivePane("mailbox")}
      >
        <SwipeLayer ref={swipeLayerRef} />
        <ModeChipScope enabled={modeChips} messageIds={chipIds}>
          {modeChips ? <ModeChipReason messageId={focusedRow?.id} /> : null}
          {/* Rows stop at the page frame on a wide screen; the scrollbar stays at the edge. */}
          <div
            className="@container mode-frame"
            style={{ height: virtualizer.getTotalSize(), position: "relative" }}
          >
            {virtualItems.map((virtualItem) => {
              const item = flat[virtualItem.index];
              if (!item) return null;
              return (
                <div
                  key={virtualItem.key}
                  data-index={virtualItem.index}
                  ref={virtualizer.measureElement}
                  className="absolute left-0 top-0 w-full"
                  style={{ transform: `translateY(${virtualItem.start}px)` }}
                >
                  {item.kind === "header" ? (
                    <GroupHeader group={item.group} airy={airyHeaders} />
                  ) : renderRow ? (
                    renderRow(item.row, {
                      domId: domId(item.row),
                      focused:
                        listFocused &&
                        focusedRow !== undefined &&
                        rowKey(focusedRow) === rowKey(item.row),
                      open: item.row.thread_id === activeThreadId,
                      selected: !readOnly && selectedIds.has(rowKey(item.row)),
                      position: (rowIndexById.get(rowKey(item.row)) ?? 0) + 1,
                      setSize: rows.length,
                      onOpen: handleOpen,
                    })
                  ) : (
                    <MailboxRow
                      row={item.row}
                      domId={domId(item.row)}
                      selected={!readOnly && selectedIds.has(rowKey(item.row))}
                      position={(rowIndexById.get(rowKey(item.row)) ?? 0) + 1}
                      setSize={rows.length}
                      lit={
                        focusedRow !== undefined &&
                        activePane !== "sidebar" &&
                        rowKey(focusedRow) === rowKey(item.row)
                      }
                      via={viaRef.current}
                      selecting={selecting}
                      readOnly={readOnly}
                      onOpen={handleOpen}
                      onToggleSelection={onToggleSelection}
                      onQuickAction={onQuickAction}
                      rowAction={rowAction}
                      inboxMark={inboxMark}
                      sentLens={sentLens}
                    />
                  )}
                </div>
              );
            })}
          </div>
        </ModeChipScope>
        {hasMore || loadingMore ? (
          <div className="px-4 py-3 text-center text-xs tabular-nums text-muted-foreground">
            {loadingMore ? "Loading more…" : ""}
          </div>
        ) : rows.length > 20 ? (
          <div className="px-4 py-4 text-center text-xs tabular-nums text-muted-foreground">
            End of list
          </div>
        ) : null}
      </div>
    </div>
  );
}

function GroupHeader({ group, airy }: { group: MessageGroupView; airy: boolean }) {
  const navigate = useNavigate();
  const more = group.more;
  const action = group.action;
  return (
    <div
      role="presentation"
      className={cn(
        "flex items-end gap-2 bg-background pl-7 pr-4 text-xs font-semibold text-muted-foreground",
        airy ? "h-[40px] pl-7 pr-5 pb-1.5" : "h-[30px] border-b border-border/60 pb-1",
      )}
    >
      <span className="shrink-0 whitespace-nowrap">{group.label}</span>
      {typeof group.count === "number" ? (
        <span className="shrink-0 font-semibold tabular-nums text-unread-marker">
          {group.count}
        </span>
      ) : null}
      {action ? (
        <button
          type="button"
          data-testid={`group-action-${group.id}`}
          onClick={() => void navigate({ href: action.href })}
          className="ml-auto inline-flex min-w-0 cursor-pointer items-center gap-1.5 rounded-sm normal-case tracking-normal text-primary outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring"
        >
          <span className="truncate">{action.label}</span>
        </button>
      ) : null}
      {more ? (
        <button
          type="button"
          onClick={() => void navigate({ href: more.href })}
          className={cn(
            "shrink-0 cursor-pointer whitespace-nowrap rounded-sm normal-case tracking-normal outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring",
            !action && "ml-auto",
          )}
        >
          {more.label}
        </button>
      ) : null}
    </div>
  );
}
