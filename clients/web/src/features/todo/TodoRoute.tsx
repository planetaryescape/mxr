import { ActionKey } from "@/components/ActionKey";
import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useParams } from "@tanstack/react-router";
import { ChevronRight } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";

import { replyIntent, useComposeUi } from "@/features/compose/composeUiStore";
import { openMailDialog } from "@/features/mail-actions/mailDialogStore";
import { FinishingMoment } from "@/features/low-tide/FinishingMoment";
import { useLowTide } from "@/features/low-tide/lowTideMemory";
import { NextPlace } from "@/features/modes/NextPlace";
import { PageEmpty, PageError } from "@/components/PageParts";
import { TodoSkeleton } from "@/features/modes/ModeSkeletons";
import { useReaderNav } from "@/features/mailbox/readerNav";
import { PageHint } from "@/features/hints/PageHint";
import { useActiveHintDismiss, useHint } from "@/features/hints/useHint";
import { useModeGuide, type ModeGuide } from "@/features/modes/api";
import { ModeFrame } from "@/components/ModeFrame";
import { PageFrame } from "@/components/PageFrame";
import { PlaceLayout } from "@/features/places/PlaceLayout";
import { useAdvanceOnRemoval } from "@/hooks/useAdvanceOnRemoval";
import { SINGLE_PANE_QUERY, useMediaQuery } from "@/hooks/useMediaQuery";
import { useDelayedPending } from "@/hooks/useDelayedPending";
import { pickSearch, useSearchParam } from "@/hooks/useSearchParam";
import { useShortcutScope } from "@/hooks/useShortcutScope";
import { getRuntimeNavigate } from "@/lib/actions/runtime";
import { cn } from "@/lib/utils";
import { useScopeController } from "@/lib/keys/controllers";
import { useMailboxPane } from "@/state/mailboxPaneStore";
import { useLitReason } from "@/state/litReasonStore";
import { litRow } from "@/lib/listAdvance";
import { stripKeys } from "@/lib/actions/definition";
import { usePageKeys } from "@/state/pageKeysStore";
import { useUiPrefs } from "@/state/uiPrefsStore";

import { fetchRunway, TODO_KEY, type Todo, type TodoRunway } from "./api";
import { TodoCatchupView, TodoExpiredView } from "./TodoCatchupView";
import { TodoDetail } from "./TodoDetail";
import { groupLabel } from "./todoFacts";
import { TodoRow } from "./TodoRow";
import { TodoEmptyRunway, TodoUncertainty } from "./TodoEmptyRunway";
import { openCount, primaryAction, runwayItems, type RunwayItem } from "./todoRows";
import { useSettling } from "@/features/modes/settling";
import { putOff, restoreTodos, tickOff, useTodoHidden } from "./todoVerbs";
import type { LampVia } from "@/components/Row";
import { useThreadModesMap } from "@/features/modes/membership";
import { SectionHeading } from "@/components/SectionHeading";
import { listMotions } from "@/features/modes/listMotions";
import { useMarkRowSeen } from "@/features/modes/rowSeen";

export function useRunway() {
  const account = useUiPrefs((s) => s.accountScope);
  const scope = account ?? "all";
  const seen = useRef(new Set<string>());
  const [expired, setExpired] = useState<Record<string, number>>({});
  const runway = useQuery({
    queryKey: [...TODO_KEY, "runway", scope],
    queryFn: async () => {
      const markSeen = !seen.current.has(scope);
      seen.current.add(scope);
      const answer = await fetchRunway(account, markSeen);
      if (markSeen) {
        setExpired((counts) => ({
          ...counts,
          [scope]: answer.expired_since_last_looked,
        }));
      }
      return answer;
    },
    staleTime: 15_000,
    refetchInterval: 60_000,
  });
  return { runway, expiredOnOpen: expired[scope] ?? 0 };
}

const TODO_LIST_SEARCH = ["view", "row", "source"] as const;

export function TodoRoute({ view }: { view?: "catchup" | "expired" }) {
  const { runway, expiredOnOpen } = useRunway();
  const threadIds = useCallback(() => {
    const data = runway.data;
    if (!data) return [];
    return runwayItems(data, { whenever: true, done: false })
      .map((item) => item.todo.thread_id)
      .filter((id): id is string => Boolean(id));
  }, [runway.data]);
  const [detailSlot, setDetailSlot] = useState<HTMLElement | null>(null);
  const hasRows =
    !view &&
    runway.data !== undefined &&
    openCount(runway.data) + runway.data.done_this_week.length > 0;
  return (
    <PlaceLayout
      basePath="/todos"
      label="Todos"
      threadIds={threadIds}
      detail={
        hasRows ? (
          <section
            ref={setDetailSlot}
            aria-label="Selected to-do"
            tabIndex={-1}
            className="min-h-0 min-w-0 flex-1 overflow-y-auto bg-background outline-none"
          />
        ) : undefined
      }
      keepSearch={TODO_LIST_SEARCH}
    >
      {view === "catchup" ? (
        <TodoCatchupView runway={runway.data} />
      ) : view === "expired" ? (
        <TodoExpiredView />
      ) : (
        <Runway status={runway} expiredOnOpen={expiredOnOpen} detailSlot={detailSlot} />
      )}
    </PlaceLayout>
  );
}

function Runway({
  status,
  expiredOnOpen,
  detailSlot,
}: {
  status: ReturnType<typeof useRunway>["runway"];
  expiredOnOpen: number;
  detailSlot: HTMLElement | null;
}) {
  const guide = useModeGuide("todo");
  const phase = useDelayedPending(status.isLoading);
  const data = status.data;
  return (
    <>
      <TodoHeader runway={phase === "ready" ? data : undefined} guide={guide.data} />
      {phase !== "ready" ? (
        <TodoSkeleton shown={phase === "skeleton"} />
      ) : status.isError && !data ? (
        <PageError
          framed
          title="Couldn't load Todos"
          error={status.error}
          onRetry={() => void status.refetch()}
        />
      ) : data ? (
        <Bands
          runway={data}
          guide={guide.data}
          expiredOnOpen={expiredOnOpen}
          detailSlot={detailSlot}
        />
      ) : null}
    </>
  );
}

function TodoHeader({ runway, guide }: { runway?: TodoRunway; guide?: ModeGuide }) {
  const settling = useSettling("todo")["aria-busy"];
  return (
    <PageFrame
      title="Todos"
      purpose={
        runway?.headline ? (
          <span
            data-testid="todo-headline"
            aria-busy={settling}
            className={settling ? "invisible" : undefined}
          >
            {runway.headline}
          </span>
        ) : (
          (guide?.header ?? runway?.header ?? "What your email needs from you.")
        )
      }
    />
  );
}

function BandHeading({ children, count }: { children: ReactNode; count?: number }) {
  return (
    <SectionHeading className="mx-5 mb-1 mt-4" count={count}>
      {children}
    </SectionHeading>
  );
}

function FoldLine({
  label,
  count,
  open,
  onToggle,
  testId,
}: {
  label: string;
  count: number;
  open: boolean;
  onToggle: () => void;
  testId: string;
}) {
  return (
    <button
      type="button"
      data-testid={testId}
      aria-expanded={open}
      onClick={onToggle}
      className="type-eyebrow inline-flex min-h-7 pointer-coarse:min-h-11 items-center gap-1.5 text-text-2 hover:text-text-1"
    >
      {label} <span className="tabular-nums font-normal">{count}</span>
      <ChevronRight aria-hidden className={open ? "size-3.5 rotate-90" : "size-3.5"} />
    </button>
  );
}

function Bands({
  runway,
  guide,
  expiredOnOpen,
  detailSlot,
}: {
  runway: TodoRunway;
  guide?: ModeGuide;
  expiredOnOpen: number;
  detailSlot: HTMLElement | null;
}) {
  const singlePane = useMediaQuery(SINGLE_PANE_QUERY);
  const touch = useMediaQuery("(pointer: coarse)");
  const nav = useReaderNav();
  const params = useParams({ strict: false }) as { threadId?: string };
  const activePane = useMailboxPane((s) => s.activePane);
  const setActivePane = useMailboxPane((s) => s.setActivePane);
  const navigate = useNavigate();
  const hidden = useTodoHidden((s) => s.hidden);
  const leaving = useTodoHidden((s) => s.leaving);
  const via = useRef<LampVia>("key");
  const [open, setOpen] = useState({ whenever: true, done: false });
  const [cursorId, setCursorId] = useSearchParam("row");
  const [expandedId, setExpandedId] = useSearchParam("source");
  const items = useMemo(() => runwayItems(runway, open, hidden), [runway, open, hidden]);
  const linkedRow = useRef(cursorId);
  useEffect(() => {
    const linked = linkedRow.current;
    linkedRow.current = null;
    if (!linked || items.some((item) => item.todo.id === linked)) return;
    const band = runwayItems(runway, { whenever: true, done: true }, hidden).find(
      (item) => item.todo.id === linked,
    )?.band;
    if (band === "whenever" || band === "done") setOpen((was) => ({ ...was, [band]: true }));
  }, [hidden, items, runway]);
  const live = useMemo(() => items.filter((item) => !leaving.has(item.todo.id)), [items, leaving]);
  const index = litRow(
    live.findIndex((item) => item.todo.id === cursorId),
    params.threadId ? live.findIndex((item) => item.todo.thread_id === params.threadId) : undefined,
  );
  const current: RunwayItem | undefined = live[index];
  const itemIds = useMemo(() => live.map((item) => item.todo.id), [live]);
  const openEmailStays = Boolean(params.threadId && nav?.isHeld?.(params.threadId));
  useAdvanceOnRemoval({
    ids: itemIds,
    selectedId: cursorId,
    onAdvance: (next) => setCursorId(openEmailStays ? null : next),
    onEmpty: () => setCursorId(null),
  });
  const listRef = useRef<HTMLDivElement>(null);
  const currentId = current?.todo.id;
  useEffect(() => {
    listRef.current?.querySelector(`[data-focused="true"]`)?.scrollIntoView({ block: "nearest" });
  }, [currentId]);
  const markedThreads = useMemo(
    () => items.flatMap((item) => (item.todo.thread_id ? [item.todo.thread_id] : [])),
    [items],
  );
  const memberships = useThreadModesMap(markedThreads).data;

  const hasItems = openCount(runway) > 0;
  const firstRow = items.find((item) => item.band !== "done");
  const runwayHint = useHint("todo", "todo.runway", {
    ready: firstRow !== undefined,
    alone: items.length === 1 && runway.catchup_count === 0,
  });
  const { dismiss: dismissRunwayHint } = runwayHint;
  const closeHint = useActiveHintDismiss();

  const markRowSeen = useMarkRowSeen("todo");
  const openedThread = useRef<string | undefined>(undefined);
  useEffect(() => {
    if (!params.threadId) {
      openedThread.current = undefined;
      return;
    }
    if (openedThread.current === params.threadId) return;
    const opened =
      current?.todo.thread_id === params.threadId
        ? current.todo
        : live.find((item) => item.todo.thread_id === params.threadId)?.todo;
    if (opened) {
      openedThread.current = params.threadId;
      markRowSeen(opened);
      setCursorId(opened.id);
    }
  }, [params.threadId, current, live, markRowSeen, setCursorId]);
  useEffect(() => {
    if (detailSlot && currentId) detailSlot.scrollTop = 0;
  }, [currentId, detailSlot]);
  const followed = useRef(currentId);
  const currentThread = current?.todo.thread_id;
  useEffect(() => {
    const was = followed.current;
    followed.current = currentId;
    if (!was || !currentId || was === currentId || !params.threadId) return;
    if (currentThread === params.threadId || openedThread.current !== params.threadId) return;
    if (currentThread) {
      openedThread.current = currentThread;
      nav?.open(currentThread, { focusReader: false });
    } else {
      nav?.close();
    }
  }, [currentId, currentThread, nav, params.threadId]);
  const openEmail = useCallback(
    (todo: Todo) => {
      dismissRunwayHint();
      if (todo.thread_id) {
        setCursorId(todo.id);
        openedThread.current = todo.thread_id;
        markRowSeen(todo);
        nav?.open(todo.thread_id);
      }
    },
    [dismissRunwayHint, nav, markRowSeen, setCursorId],
  );
  const openResolutionEmail = useCallback(
    (todo: Todo, threadId: string, messageId: string) => {
      openedThread.current = threadId;
      markRowSeen(todo);
      setActivePane("reader");
      void navigate({
        to: "/todos/$threadId",
        params: { threadId },
        search: (prev) => ({
          ...pickSearch(prev, TODO_LIST_SEARCH),
          mid: messageId,
          title: todo.title,
        }),
      });
    },
    [navigate, setActivePane, markRowSeen],
  );
  const runPrimary = useCallback(
    (todo: Todo) => {
      const action = primaryAction(todo);
      if (!action) return;
      dismissRunwayHint();
      if (action.kind === "reply") {
        useComposeUi.getState().openCompose(replyIntent(action.messageId, "single"), "overlay");
        return;
      }
      if (action.kind === "email" && todo.thread_id) {
        openedThread.current = todo.thread_id;
        markRowSeen(todo);
        setActivePane("reader");
        void navigate({
          to: "/todos/$threadId",
          params: { threadId: todo.thread_id },
          search: (prev) => ({
            ...pickSearch(prev, TODO_LIST_SEARCH),
            link: action.url,
            mid: action.messageId,
            title: todo.title,
            domain: action.domain,
          }),
        });
        return;
      }
      openEmail(todo);
    },
    [dismissRunwayHint, navigate, openEmail, setActivePane, markRowSeen],
  );
  const done = useCallback(
    (todo: Todo, how: LampVia) => {
      dismissRunwayHint();
      via.current = how;
      void tickOff(todo, how);
    },
    [dismissRunwayHint],
  );
  const restore = useCallback((todo: Todo) => void restoreTodos([todo]), []);
  const expandedRef = useRef(expandedId);
  expandedRef.current = expandedId;
  const toggleDetails = useCallback(
    (todo: Todo) => {
      setCursorId(todo.id);
      if (singlePane) setExpandedId(expandedRef.current === todo.id ? null : todo.id);
      else if (params.threadId) nav?.close();
    },
    [nav, params.threadId, setCursorId, setExpandedId, singlePane],
  );
  const select = useCallback(
    (todo: Todo) => {
      via.current = "pointer";
      if (singlePane) toggleDetails(todo);
      else setCursorId(todo.id);
    },
    [setCursorId, singlePane, toggleDetails],
  );
  const showDetails = (todo: Todo) => {
    if (singlePane || params.threadId || !detailSlot) toggleDetails(todo);
    else detailSlot.scrollBy({ top: detailSlot.clientHeight * 0.85 });
  };

  const move = (delta: number) => {
    const next = live[Math.min(live.length - 1, Math.max(0, index + delta))];
    if (!next) return;
    via.current = "key";
    setCursorId(next.todo.id);
  };
  const actionable = current && current.band !== "done" ? current.todo : undefined;
  const openView = (view: "catchup" | "expired") =>
    getRuntimeNavigate().navigate(`/todos?view=${view}`);

  useShortcutScope("todo", !params.threadId || activePane !== "reader");
  useScopeController("todo", {
    down: () => move(1),
    up: () => move(-1),
    ...listMotions(move),
    primary: () => {
      if (!current) return;
      if (current.band === "done") restore(current.todo);
      else runPrimary(current.todo);
    },
    done: () => actionable && done(actionable, "key"),
    dismiss: () => actionable && openMailDialog({ kind: "todo-correct", todo: actionable }),
    schedule: () => actionable && openMailDialog({ kind: "todo-schedule", todo: actionable }),
    laterEvening: () => actionable && putOff(actionable, "tonight"),
    laterTomorrow: () => actionable && putOff(actionable, "tomorrow"),
    laterDays: () => actionable && putOff(actionable, "in_3_days"),
    laterWeek: () => actionable && putOff(actionable, "monday"),
    edit: () => actionable && openMailDialog({ kind: "todo-edit", todo: actionable }),
    openEmail: () => current?.todo.thread_id && openEmail(current.todo),
    details: () => current && showDetails(current.todo),
    runway: () => undefined,
    expired: () => openView("expired"),
    catchup: () => openView("catchup"),
    closeHint: () => {
      if (expandedId !== null) setExpandedId(null);
      else closeHint?.();
    },
  });

  useLitReason(current?.todo.why, null, current?.todo.account_id);
  const listLive = !params.threadId || activePane !== "reader";
  usePageKeys(current && listLive ? stripKeys(current.band === "done" ? "todo.done" : "todo") : []);

  const { byBand, position } = useMemo(() => {
    const grouped: Record<RunwayItem["band"], RunwayItem[]> = {
      now: [],
      coming: [],
      whenever: [],
      done: [],
    };
    const positions = new Map<RunwayItem, number>();
    items.forEach((item, at) => {
      grouped[item.band].push(item);
      positions.set(item, at);
    });
    return { byBand: grouped, position: positions };
  }, [items]);
  const { now: nowItems, coming: comingItems, whenever: wheneverItems, done: doneItems } = byBand;
  const othersWait =
    runway.catchup_count + (runway.might_need_you?.length ?? 0) + runway.whenever.length > 0;
  const clearUnconfirmed = nowItems.length === 0 && runway.now.length > 0 && othersWait;
  const neverHadAny = !hasItems && runway.done_this_week.length === 0 && runway.catchup_count === 0;
  const finished = useLowTide(
    "todo",
    neverHadAny,
    nowItems.some((item) => !leaving.has(item.todo.id)),
    { daily: true },
  );

  const row = (item: RunwayItem) => {
    const at = position.get(item) ?? 0;
    return (
      <TodoRow
        key={item.todo.id}
        todo={item.todo}
        band={item.band}
        index={at}
        lit={item.todo.id === current?.todo.id}
        via={via.current}
        touch={touch && singlePane}
        details={singlePane && expandedId === item.todo.id}
        modes={item.todo.thread_id ? memberships?.get(item.todo.thread_id) : undefined}
        onSelect={select}
        onDone={done}
        onRestore={restore}
        onOpenEmail={openEmail}
        onToggleDetails={toggleDetails}
        onOpenResolution={openResolutionEmail}
        hint={
          item === firstRow && runwayHint.hint ? (
            <PageHint hint={runwayHint.hint} onDismiss={runwayHint.dismiss} />
          ) : undefined
        }
      />
    );
  };

  if (neverHadAny) {
    return (
      <TodoEmptyRunway
        runway={runway}
        lead={runway.empty_state ?? guide?.never_had_any ?? ""}
        addOne={guide?.add_one?.replaceAll("`", "") ?? ""}
        onOpenSource={(threadId) => navigate({ to: "/todos/$threadId", params: { threadId } })}
      />
    );
  }

  const groups: { label: string; items: RunwayItem[] }[] = [];
  for (const item of comingItems) {
    const label = item.group ?? "";
    const group = groups.at(-1);
    if (group && group.label === label) group.items.push(item);
    else groups.push({ label, items: [item] });
  }

  const olderOnes =
    runway.catchup_count > 0 ? (
      <span data-testid="catchup-line">
        <Link
          to="/todos"
          search={{ view: "catchup" }}
          className="text-text-1 underline decoration-border-strong underline-offset-4 hover:decoration-primary"
        >
          {runway.catchup_count === 1 ? "Go through it" : "Go through the older ones"}
        </Link>
        <ActionKey id="todo.catchup" className="ml-2 pointer-coarse:hidden" />
      </span>
    ) : null;

  return (
    <div ref={listRef} className="@container/list min-h-0 flex-1 overflow-y-auto pb-6">
      <ModeFrame>
        {olderOnes && (nowItems.length > 0 || finished) ? (
          <p className="type-body mx-5 mt-3 text-text-2">{olderOnes}</p>
        ) : null}

        <div>
          {nowItems.length > 0 || clearUnconfirmed ? (
            <BandHeading count={nowItems.length}>Now</BandHeading>
          ) : null}
          {nowItems.length > 0 ? (
            <ul aria-label="Now" className="grid grid-cols-[minmax(0,1fr)] gap-0.5">
              {nowItems.map(row)}
            </ul>
          ) : (
            <div
              data-testid="todo-empty"
              aria-busy={clearUnconfirmed || undefined}
              className={cn("mx-5 py-2", clearUnconfirmed && "invisible")}
            >
              {finished ? (
                <PageEmpty
                  moment={<FinishingMoment />}
                  title={runway.empty_state ?? guide?.clear_for_now ?? "Clear for now."}
                  body={<NextPlace current="todo" />}
                />
              ) : (
                <p className="type-body text-text-2">
                  {runway.empty_state ?? guide?.clear_for_now} {olderOnes}
                </p>
              )}
            </div>
          )}

          {groups.length > 0 ? (
            <>
              <BandHeading>Coming up</BandHeading>
              {groups.map((group) => (
                <section key={group.label} aria-label={group.label} data-testid="coming-week">
                  <h3 className="type-meta mx-5 mb-0.5 mt-2 text-text-2">
                    {groupLabel(group.label)}
                  </h3>
                  <ul className="grid grid-cols-[minmax(0,1fr)] gap-0.5">{group.items.map(row)}</ul>
                </section>
              ))}
            </>
          ) : null}

          {runway.whenever.length > 0 ? (
            <div className="mt-4">
              <div className="mx-5 mb-0.5">
                <FoldLine
                  label="Whenever"
                  count={runway.whenever.length}
                  open={open.whenever}
                  onToggle={() => setOpen({ ...open, whenever: !open.whenever })}
                  testId="whenever-toggle"
                />
              </div>
              {wheneverItems.length > 0 ? (
                <ul aria-label="Whenever" className="grid grid-cols-[minmax(0,1fr)] gap-0.5">
                  {wheneverItems.map(row)}
                </ul>
              ) : null}
            </div>
          ) : null}
          {runway.done_this_week.length > 0 ? (
            <div className="mt-4">
              <div className="mx-5 mb-0.5">
                <FoldLine
                  label="Done this week"
                  count={runway.done_this_week.length}
                  open={open.done}
                  onToggle={() => setOpen({ ...open, done: !open.done })}
                  testId="done-toggle"
                />
              </div>
              {doneItems.length > 0 ? (
                <ul aria-label="Done this week" className="grid grid-cols-[minmax(0,1fr)] gap-0.5">
                  {doneItems.map(row)}
                </ul>
              ) : null}
            </div>
          ) : null}

          <TodoUncertainty
            items={runway.might_need_you}
            onOpenSource={(threadId) => navigate({ to: "/todos/$threadId", params: { threadId } })}
          />

          {expiredOnOpen > 0 ? (
            <p data-testid="expired-line" className="mx-5 mt-5 text-xs text-muted-foreground">
              {expiredOnOpen} expired since you last looked.{" "}
              <Link
                to="/todos"
                search={{ view: "expired" }}
                className="text-foreground underline decoration-border-strong underline-offset-4 hover:decoration-primary"
              >
                See them
              </Link>
            </p>
          ) : null}
        </div>
      </ModeFrame>
      {detailSlot && current
        ? createPortal(
            <TodoDetail
              key={current.todo.id}
              todo={current.todo}
              done={current.band === "done"}
              onDone={(todo) => done(todo, "pointer")}
              onRestore={restore}
              onOpenEmail={openEmail}
              onOpenResolution={openResolutionEmail}
            />,
            detailSlot,
          )
        : null}
    </div>
  );
}
