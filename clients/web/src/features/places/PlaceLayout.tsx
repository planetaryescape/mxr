import { Outlet, useNavigate, useParams } from "@tanstack/react-router";
import { useCallback, useEffect, useMemo, useRef, type ReactNode } from "react";

import { ResizableHandle, ResizablePanel, ResizablePanelGroup } from "@/components/ui/resizable";
import { LIST_PANE_SIZE } from "@/features/mailbox/listPane";
import { FramePanesContext } from "@/components/PageFrame";
import { ReaderNavContext, type ReaderNav } from "@/features/mailbox/readerNav";
import { useAdvanceOnRemoval, useRouteStillShows } from "@/hooks/useAdvanceOnRemoval";
import { SINGLE_PANE_QUERY, useMediaQuery } from "@/hooks/useMediaQuery";
import { pickSearch } from "@/hooks/useSearchParam";
import { useSplitPane } from "@/hooks/useSplitPane";
import { letterIsOpen, useStayListed } from "@/hooks/useStayOpen";
import { ownsKeyboard } from "@/lib/keys/dispatcher";
import { refocusPaneAfter } from "@/lib/keys/focusPane";
import { useKeysFollowThread } from "@/features/mailbox/useKeysFollowThread";
import { useMailboxPane } from "@/state/mailboxPaneStore";
import { useUiPrefs } from "@/state/uiPrefsStore";

const NO_KEYS: readonly string[] = [];

export function PlaceLayout({
  basePath,
  label,
  threadIds,
  wideReader = false,
  keepSearch = NO_KEYS,
  detail,
  children,
}: {
  basePath: "/newsletters" | "/notices" | "/todos" | "/records";
  label: string;
  threadIds: () => string[];
  wideReader?: boolean;
  keepSearch?: readonly string[];
  detail?: ReactNode;
  children: ReactNode;
}) {
  const navigate = useNavigate();
  const params = useParams({ strict: false }) as { threadId?: string };
  const threadOpen = Boolean(params.threadId);
  const singlePane = useMediaQuery(SINGLE_PANE_QUERY);
  const readerLayout = useUiPrefs((s) => s.readerLayout);
  const setActivePane = useMailboxPane((s) => s.setActivePane);
  const hideList = threadOpen && (singlePane || wideReader || readerLayout === "full");
  const showDetail = Boolean(detail) && !threadOpen && !singlePane;
  const split = (threadOpen && !hideList) || showDetail;
  const panes = useMemo(() => ({ split }), [split]);
  const pane = useSplitPane(`place${basePath.replace("/", ":")}`, LIST_PANE_SIZE, {
    active: split,
  });

  const takeKeys = useKeysFollowThread(params.threadId);

  const open = useCallback(
    (threadId: string, options?: { focusReader?: boolean; messageId?: string }) => {
      takeKeys(threadId, options);
      void navigate({
        to: `${basePath}/${encodeURIComponent(threadId)}`,
        search: (prev: Record<string, unknown>) => ({
          ...pickSearch(prev, keepSearch),
          message: options?.messageId,
        }),
      } as never);
    },
    [basePath, keepSearch, navigate, takeKeys],
  );
  const close = useCallback(() => {
    setActivePane("mailbox");
    void refocusPaneAfter(
      navigate({
        to: basePath,
        search: (prev: Record<string, unknown>) => pickSearch(prev, keepSearch),
      } as never),
    );
  }, [basePath, keepSearch, navigate, setActivePane]);

  useEffect(() => {
    if (!threadOpen) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      if (event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
      if (ownsKeyboard(event.target) || document.querySelector('[role="dialog"]')) return;
      event.preventDefault();
      close();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [close, threadOpen]);

  const account = useUiPrefs((s) => s.accountScope);
  const listed = useMemo(() => threadIds().map((id) => ({ id, threadIds: [id] })), [threadIds]);
  const { items, isHeld } = useStayListed(listed, {
    openId: params.threadId ?? null,
    scope: account ?? "all",
  });
  const ids = useMemo(() => items.map((item) => item.id), [items]);
  const idsRef = useRef(ids);
  idsRef.current = ids;
  const isListed = useCallback((id: string) => idsRef.current.includes(id), []);
  const holding = items !== listed;
  const siblings = useCallback(() => (holding ? ids : threadIds()), [holding, ids, threadIds]);
  const stillShows = useRouteStillShows();
  const expectRemoval = useAdvanceOnRemoval({
    ids,
    selectedId: params.threadId ?? null,
    busy: letterIsOpen,
    onAdvance: (next, from) => {
      if (from !== null && !stillShows(from)) return;
      open(next, {
        focusReader: useMailboxPane.getState().activePane === "reader",
      });
    },
    onEmpty: (removed) => {
      if (stillShows(removed)) close();
    },
  });
  const nav = useMemo<ReaderNav>(
    () => ({ threadIds: siblings, open, close, expectRemoval, isListed, isHeld }),
    [close, expectRemoval, isHeld, isListed, open, siblings],
  );

  return (
    <ReaderNavContext.Provider value={nav}>
      <FramePanesContext.Provider value={panes}>
        <ResizablePanelGroup className="relative min-h-0 min-w-0 flex-1" {...pane.groupProps}>
          <ResizablePanel
            id="place-list"
            data-parked={hideList || undefined}
            {...pane.sidePanelProps}
            className="flex min-h-0 flex-col"
          >
            <section
              aria-label={label}
              data-mode-pane=""
              tabIndex={-1}
              className="mode-page flex min-h-0 min-w-0 flex-1 flex-col bg-background outline-none"
            >
              {children}
            </section>
          </ResizablePanel>
          {/* The handle and reader stay mounted, parked off screen while
            unused (app.css): registering either with the library on open
            reads layout mid-commit, which pushed opening a conversation
            past the speed gate. */}
          <ResizableHandle
            aria-label={`Resize ${label} list`}
            data-parked={!split || undefined}
            {...pane.handleProps}
          />
          <ResizablePanel
            id="place-reader"
            data-parked={!(threadOpen || showDetail) || undefined}
            {...pane.otherPanelProps}
            className="flex min-h-0 min-w-0"
          >
            {threadOpen ? (
              <div className="reader-arrive flex min-h-0 min-w-0 flex-1">
                <Outlet />
              </div>
            ) : showDetail ? (
              detail
            ) : null}
          </ResizablePanel>
        </ResizablePanelGroup>
      </FramePanesContext.Provider>
    </ReaderNavContext.Provider>
  );
}
