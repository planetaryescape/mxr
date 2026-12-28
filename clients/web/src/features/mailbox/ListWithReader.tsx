import { Outlet, useNavigate, useParams } from "@tanstack/react-router";
import { Filter } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";

import { LIST_PANE_SIZE } from "./listPane";
import { MailboxList, type MailboxListProps } from "./MailboxList";
import { useAdvanceOnRemoval, useRouteStillShows } from "@/hooks/useAdvanceOnRemoval";
import { useDelayedPending } from "@/hooks/useDelayedPending";
import { ReaderNavContext, type ReaderNav } from "./readerNav";
import type { MessageGroupView, MessageRowView } from "./types";
import { DaemonUnavailableError } from "@/api/client";
import { ModeFrame } from "@/components/ModeFrame";
import { PageEmpty, PageError, PageSkeleton } from "@/components/PageParts";
import { FramePanesContext, PageFrame, type PageAction } from "@/components/PageFrame";
import { Button } from "@/components/ui/button";
import { ResizableHandle, ResizablePanel, ResizablePanelGroup } from "@/components/ui/resizable";
import { SINGLE_PANE_QUERY, useMediaQuery } from "@/hooks/useMediaQuery";
import { useSplitPane } from "@/hooks/useSplitPane";
import { letterIsOpen, useStayInGroups } from "@/hooks/useStayOpen";
import { formatChord } from "@/lib/keys/chord";
import { isComposingKey } from "@/lib/keys/composition";
import { focusActivePane } from "@/lib/keys/focusPane";
import { useMailboxPane } from "@/state/mailboxPaneStore";
import { useUiPrefs } from "@/state/uiPrefsStore";

import { useKeysFollowThread } from "./useKeysFollowThread";

export interface ListStatus {
  isLoading: boolean;
  isError: boolean;
  error: Error | null;
  refetch: () => unknown;
  fetchStatus?: "fetching" | "paused" | "idle";
  data?: unknown;
}

interface ListWithReaderProps extends Pick<
  MailboxListProps,
  | "hasMore"
  | "loadingMore"
  | "onLoadMore"
  | "onViewChange"
  | "readOnly"
  | "rowAction"
  | "onRowActionKey"
  | "queueLabel"
  | "empty"
  | "renderRow"
  | "airyHeaders"
  | "interceptVerb"
  | "swipeActions"
  | "rowGists"
  | "modeChips"
  | "inboxMark"
  | "sentLens"
  | "neverArchives"
  | "selectAllLabel"
> {
  basePath: string;
  title: string;
  titleContent?: ReactNode;
  purpose?: ReactNode;
  meta?: ReactNode | ((kept: number) => ReactNode);
  primary?: ReactNode;
  overflow?: readonly PageAction[];
  toolbar?: ReactNode;
  footer?: ReactNode;
  groups: MessageGroupView[];
  scopeKey: string;
  status: ListStatus;
  keepOpened?: boolean;
  preserveSearch?: boolean;
  onFilterKey?: () => void;
}

export function ListWithReader({
  basePath,
  title,
  titleContent,
  purpose,
  meta,
  primary,
  overflow,
  toolbar,
  footer,
  groups: listedGroups,
  scopeKey,
  status,
  empty,
  keepOpened = false,
  preserveSearch = false,
  onFilterKey,
  ...listProps
}: ListWithReaderProps) {
  const navigate = useNavigate();
  const params = useParams({ strict: false }) as { threadId?: string };
  const threadId = params.threadId;
  const groups = useStayInGroups(listedGroups, {
    openId: threadId ?? null,
    scope: scopeKey,
    keepOpened,
  });
  const singlePane = useMediaQuery(SINGLE_PANE_QUERY);
  const readerLayout = useUiPrefs((s) => s.readerLayout);
  const setActivePane = useMailboxPane((s) => s.setActivePane);
  const threadOpen = Boolean(threadId);
  const phase = useDelayedPending(status.isLoading);
  const hasData = status.data !== undefined || groups.length > 0;
  const [filterOpen, setFilterOpen] = useState(false);
  const [filter, setFilter] = useState("");
  const filterRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    setFilter("");
    setFilterOpen(false);
  }, [scopeKey]);
  const visibleGroups = useMemo(() => filterGroups(groups, filter), [filter, groups]);
  const loadedCount = useMemo(
    () => groups.reduce((sum, group) => sum + group.rows.length, 0),
    [groups],
  );
  const listedCount = useMemo(
    () => listedGroups.reduce((sum, group) => sum + group.rows.length, 0),
    [listedGroups],
  );
  const shownCount = useMemo(
    () => visibleGroups.reduce((sum, group) => sum + group.rows.length, 0),
    [visibleGroups],
  );
  const openFilter = useCallback(() => {
    setFilterOpen(true);
    requestAnimationFrame(() => filterRef.current?.select());
  }, []);
  const hideList = threadOpen && (singlePane || readerLayout === "full");
  const split = threadOpen && !hideList;
  const panes = useMemo(() => ({ split }), [split]);
  const pane = useSplitPane("mail-list", LIST_PANE_SIZE, { active: split });

  const takeKeys = useKeysFollowThread(threadId);

  const open = useCallback(
    (id: string, options?: { focusReader?: boolean }) => {
      takeKeys(id, options);
      void navigate({
        to: `${basePath}/${encodeURIComponent(id)}`,
        search: preserveSearch ? (previous: Record<string, unknown>) => previous : undefined,
      });
    },
    [basePath, navigate, preserveSearch, takeKeys],
  );
  const close = useCallback(() => {
    setActivePane("mailbox");
    void navigate({
      to: basePath,
      search: preserveSearch ? (previous: Record<string, unknown>) => previous : undefined,
    });
  }, [basePath, navigate, preserveSearch, setActivePane]);
  const onOpenRow = useCallback(
    (row: MessageRowView, options: { focusReader: boolean }) => open(row.thread_id, options),
    [open],
  );
  const loadedIds = useMemo(
    () => [...new Set(groups.flatMap((group) => group.rows.map((row) => row.thread_id)))],
    [groups],
  );
  const loadedIdsRef = useRef(loadedIds);
  loadedIdsRef.current = loadedIds;
  const isListed = useCallback((id: string) => loadedIdsRef.current.includes(id), []);
  const stillShows = useRouteStillShows();
  const expectRemoval = useAdvanceOnRemoval({
    ids: loadedIds,
    ready: !status.isLoading,
    selectedId: threadId ?? null,
    busy: letterIsOpen,
    onAdvance: (next, from) => {
      if (from !== null && !stillShows(from)) return;
      open(next, { focusReader: useMailboxPane.getState().activePane === "reader" });
    },
    onEmpty: (removed) => {
      if (stillShows(removed)) close();
    },
  });
  const listLoad = useRef(listProps);
  listLoad.current = listProps;
  const loadMore = useCallback(() => {
    if (!listLoad.current.loadingMore) void listLoad.current.onLoadMore?.();
  }, []);
  const nav = useMemo<ReaderNav>(
    () => ({
      threadIds: () => [
        ...new Set(visibleGroups.flatMap((group) => group.rows.map((row) => row.thread_id))),
      ],
      open,
      close,
      expectRemoval,
      isListed,
      hasMore: listProps.hasMore && !filter.trim(),
      loadingMore: listProps.loadingMore,
      loadMore,
      queueLabel: listProps.queueLabel,
      intercept: listProps.interceptVerb,
    }),
    [
      close,
      expectRemoval,
      visibleGroups,
      isListed,
      listProps.hasMore,
      listProps.loadingMore,
      loadMore,
      filter,
      listProps.queueLabel,
      listProps.interceptVerb,
      open,
    ],
  );

  return (
    <ReaderNavContext.Provider value={nav}>
      <FramePanesContext.Provider value={panes}>
        <ResizablePanelGroup className="relative min-h-0 min-w-0 flex-1" {...pane.groupProps}>
          <ResizablePanel
            id="list-pane"
            data-parked={hideList || undefined}
            {...pane.sidePanelProps}
            className="flex min-h-0 flex-col"
          >
            <section
              aria-label={title}
              className="@container flex min-h-0 min-w-0 flex-1 flex-col bg-background"
            >
              <PageFrame
                title={title}
                titleContent={titleContent}
                eyebrow={typeof meta === "function" ? meta(loadedCount - listedCount) : meta}
                purpose={purpose}
                primary={primary}
                overflow={overflow}
              />
              {toolbar ? (
                <div className="shrink-0 border-b border-rule-soft">
                  <ModeFrame className="px-4 py-2">{toolbar}</ModeFrame>
                </div>
              ) : null}
              {filterOpen ? (
                <div className="flex shrink-0 items-center gap-2 border-b border-rule-soft px-4 py-2">
                  <Filter className="size-3.5 shrink-0 text-muted-foreground" />
                  <input
                    ref={filterRef}
                    aria-label="Filter this list"
                    value={filter}
                    onChange={(event) => setFilter(event.target.value)}
                    onKeyDown={(event) => {
                      if (isComposingKey(event)) return;
                      if (event.key === "Escape") {
                        event.preventDefault();
                        setFilter("");
                        setFilterOpen(false);
                        focusActivePane();
                      } else if (
                        event.key === "Enter" &&
                        (event.metaKey || event.ctrlKey) &&
                        filter.trim()
                      ) {
                        event.preventDefault();
                        void navigate({ to: "/search", search: { q: filter.trim() } });
                      } else if (event.key === "Enter" || event.key === "ArrowDown") {
                        event.preventDefault();
                        setActivePane("mailbox");
                        focusActivePane();
                      }
                    }}
                    placeholder="Filter loaded conversations by sender, subject or snippet"
                    className="min-w-0 flex-1 bg-transparent text-sm outline-none placeholder:text-muted-foreground"
                  />
                  <span className="shrink-0 text-xs tabular-nums text-muted-foreground">
                    {filter ? `${shownCount} of ${loadedCount}` : ""}
                  </span>
                  {filter.trim() ? (
                    <button
                      type="button"
                      onClick={() => void navigate({ to: "/search", search: { q: filter.trim() } })}
                      className="shrink-0 text-xs text-primary hover:underline"
                      title={`Search all mail (${formatChord("Mod+Enter")})`}
                    >
                      Search all mail
                    </button>
                  ) : null}
                </div>
              ) : null}
              {phase !== "ready" ? (
                <PageSkeleton
                  framed
                  lead="avatar"
                  shown={phase === "skeleton"}
                  label={`Loading ${title}`}
                />
              ) : (status.fetchStatus === "paused" || status.isError) && !hasData ? (
                <PageError
                  framed
                  title={`Couldn't load ${title}`}
                  error={status.error ?? new DaemonUnavailableError()}
                  onRetry={() => void status.refetch()}
                />
              ) : (
                <MailboxList
                  {...listProps}
                  filtering={Boolean(filter.trim())}
                  groups={visibleGroups}
                  scopeKey={scopeKey}
                  onFilter={onFilterKey ?? openFilter}
                  label={title}
                  activeThreadId={threadId}
                  previewOnFocus={threadOpen && !hideList}
                  onOpenRow={onOpenRow}
                  onCloseThread={threadOpen ? close : undefined}
                  empty={
                    filter.trim() && loadedCount > 0 ? (
                      <PageEmpty
                        framed
                        title="Nothing loaded matches"
                        body={`No conversation in this list mentions “${filter.trim()}”.`}
                        action={
                          <Button
                            size="sm"
                            variant="outline"
                            onClick={() =>
                              void navigate({ to: "/search", search: { q: filter.trim() } })
                            }
                          >
                            Search all mail
                          </Button>
                        }
                      />
                    ) : (
                      empty
                    )
                  }
                />
              )}
              {footer}
            </section>
          </ResizablePanel>
          {/* The handle and reader stay mounted, parked off screen while
            unused (app.css): registering either with the library on open
            reads layout mid-commit, which pushed opening a conversation
            past the speed gate. */}
          <ResizableHandle
            aria-label={`Resize ${title} list`}
            data-parked={!split || undefined}
            {...pane.handleProps}
          />
          <ResizablePanel
            id="reader-pane"
            data-parked={!threadOpen || undefined}
            {...pane.otherPanelProps}
            className="flex min-h-0 min-w-0"
          >
            {threadOpen ? (
              <div className="reader-arrive flex min-h-0 min-w-0 flex-1">
                <Outlet />
              </div>
            ) : null}
          </ResizablePanel>
        </ResizablePanelGroup>
      </FramePanesContext.Provider>
    </ReaderNavContext.Provider>
  );
}

function filterGroups(
  groups: readonly MessageGroupView[],
  filter: string,
): readonly MessageGroupView[] {
  const words = filter.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return groups;
  return groups
    .map((group) => ({
      ...group,
      rows: group.rows.filter((row) => {
        const recipients = (row.to ?? [])
          .map((person) => `${person.name ?? ""} ${person.email}`)
          .join(" ");
        const haystack =
          `${row.sender} ${row.sender_detail ?? ""} ${recipients} ${row.subject} ${row.snippet}`.toLowerCase();
        return words.every((word) => haystack.includes(word));
      }),
    }))
    .filter((group) => group.rows.length > 0);
}
