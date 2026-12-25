import { Link, useNavigate } from "@tanstack/react-router";
import { RotateCcw } from "lucide-react";
import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";

import { ActionKey } from "@/components/ActionKey";
import { ModeFrame } from "@/components/ModeFrame";
import { ModeMark } from "@/components/ModeMark";
import { PageFrame } from "@/components/PageFrame";
import { PageEmpty, PageError, PageSkeleton, RuledList, RuledRow } from "@/components/PageParts";
import { Row, RowVerb, type LampVia } from "@/components/Row";
import { Segmented } from "@/components/Segmented";
import { Button } from "@/components/ui/button";
import { useDelayedPending } from "@/hooks/useDelayedPending";
import { useShortcutScope } from "@/hooks/useShortcutScope";
import { shownShortcut } from "@/lib/actions/definition";
import { formatRelative, formatWhen, startOfDay } from "@/lib/format";
import { useScopeController } from "@/lib/keys/controllers";
import { useKeymapVersion } from "@/state/keymapStore";
import { useLitReason } from "@/state/litReasonStore";
import { usePageKeys } from "@/state/pageKeysStore";

import { useArrivalList, useArrivalsQuery, useCorrectionsQuery } from "./api";
import { bucketName, listTitle } from "./arrivalLine";
import { openMovePicker, reverseMove } from "./moves";
import { moveCommands } from "./moveSubjects";
import { NotSureSection } from "./NotSureSection";
import {
  isMode,
  MODE_NAMES,
  modeThreadPath,
  type ArrivalBucket,
  type ArrivalItem,
  type CorrectionData,
} from "./types";

export const ARRIVAL_VIEWS = ["visit", "today", "week", "not_sure", "corrections"] as const;
export type ArrivalView = (typeof ARRIVAL_VIEWS)[number];

const ARRIVALS_PAGE_KEYS = ["arrivals.open", "modes.move", "modes.move-sender"] as const;

const VIEW_OPTIONS: readonly (readonly [ArrivalView, string])[] = [
  ["visit", "Since last visit"],
  ["today", "Today"],
  ["week", "Last 7 days"],
  ["not_sure", "Needs sorting"],
  ["corrections", "What you taught"],
];

const BUCKET_FILTERS: readonly (readonly [ArrivalBucket | "all", string])[] = [
  ["all", "All"],
  ["messages", "Messages"],
  ["todo", "Todos"],
  ["updates", "Notices"],
  ["reading", "Newsletters"],
  ["archive", "Records"],
  ["screened_out", "Screened out"],
];

function presetSince(view: ArrivalView): string | undefined {
  const todayMs = startOfDay(new Date());
  if (view === "today") return new Date(todayMs).toISOString();
  if (view === "week") return new Date(todayMs - 6 * 86_400_000).toISOString();
  return undefined;
}

function modeLabel(mode: string): string {
  return isMode(mode as ArrivalBucket) ? MODE_NAMES[mode as keyof typeof MODE_NAMES] : mode;
}

export function ArrivalsRoute({
  bucket,
  since,
  until,
  view,
}: {
  bucket?: ArrivalBucket;
  since?: string;
  until?: string;
  view?: ArrivalView;
}) {
  const navigate = useNavigate();
  const activeView: ArrivalView = view ?? (since ? "visit" : "today");
  const effectiveSince = useMemo(
    () => (activeView === "visit" ? since : presetSince(activeView)),
    [activeView, since],
  );
  const effectiveUntil = activeView === "visit" ? until : undefined;
  const listEnabled = activeView === "visit" || activeView === "today" || activeView === "week";
  const list = useArrivalList(
    {
      bucket,
      since: effectiveSince,
      until: effectiveUntil,
    },
    listEnabled,
  );
  const arrivals = useArrivalsQuery();
  const corrections = useCorrectionsQuery(activeView === "corrections");
  const listPhase = useDelayedPending(listEnabled && list.isLoading);

  const setView = (next: ArrivalView) => {
    void navigate({
      to: "/arrivals",
      search: {
        view: next,
        bucket: next === "corrections" || next === "not_sure" ? undefined : bucket,
        since: next === "visit" ? since : undefined,
        until: next === "visit" ? until : undefined,
      },
      replace: true,
    });
  };

  const setBucket = (next: ArrivalBucket | "all") => {
    void navigate({
      to: "/arrivals",
      search: {
        view: activeView,
        bucket: next === "all" ? undefined : next,
        since: activeView === "visit" ? since : undefined,
        until: activeView === "visit" ? until : undefined,
      },
      replace: true,
    });
  };

  const title =
    activeView === "corrections"
      ? "What you taught"
      : activeView === "not_sure"
        ? "Needs sorting"
        : list.data
          ? listTitle(list.data.total, bucket, list.data.since)
          : "Arrivals";

  const purpose =
    activeView === "corrections" ? (
      "Moves and mode choices you taught mxr, newest first. Undo reverses any move."
    ) : activeView === "not_sure" ? (
      "Emails mxr couldn't place. Pick where each one belongs and mxr learns from it."
    ) : (
      <>
        Newest first.{" "}
        <span className="pointer-coarse:hidden">
          <ActionKey id="modes.move" /> moves an email, <ActionKey id="modes.move-sender" />{" "}
          everything from its sender.
        </span>
        <span className="hidden pointer-coarse:inline">
          Tap move to put an email where it belongs.
        </span>
      </>
    );

  return (
    <section
      aria-labelledby="arrivals-title"
      className="flex min-h-0 flex-1 flex-col bg-background"
    >
      <PageFrame
        titleId="arrivals-title"
        eyebrow={
          <Link
            to="/now"
            className="inline-flex min-h-6 items-center hover:text-text-1 hover:underline"
          >
            Back to Now
          </Link>
        }
        title={title}
        purpose={purpose}
        tabs={
          <Segmented
            label="Arrivals view"
            value={activeView}
            options={VIEW_OPTIONS}
            onChange={(value) => setView(value as ArrivalView)}
          />
        }
      />
      {listEnabled ? (
        <div className="shrink-0 border-b border-rule-soft px-5 py-2">
          <ModeFrame width="list">
            <div className="overflow-x-auto [scrollbar-width:none]">
              <Segmented
                label="Filter by mode"
                className="w-max"
                value={bucket ?? "all"}
                options={BUCKET_FILTERS}
                onChange={(value) => setBucket(value as ArrivalBucket | "all")}
              />
            </div>
          </ModeFrame>
        </div>
      ) : null}
      {activeView === "corrections" ? (
        <CorrectionsPanel query={corrections} />
      ) : activeView === "not_sure" ? (
        <NotSurePanel arrivals={arrivals} onShowToday={() => setView("today")} />
      ) : listPhase !== "ready" ? (
        <PageSkeleton framed lead="avatar" shown={listPhase === "skeleton"} />
      ) : list.isError ? (
        <PageError
          framed
          title="Couldn't load these emails"
          error={list.error}
          onRetry={() => void list.refetch()}
        />
      ) : list.data && list.data.items.length > 0 ? (
        <ArrivalRows items={list.data.items} total={list.data.total} />
      ) : (
        <PageEmpty
          framed
          title="No arrivals in this window"
          body={
            bucket
              ? `Nothing landed in ${bucketName(bucket)} during this window.`
              : "Nothing arrived during this window."
          }
          action={
            <div className="flex flex-wrap items-center gap-2">
              {activeView !== "today" ? (
                <Button size="sm" variant="outline" onClick={() => setView("today")}>
                  Show today
                </Button>
              ) : null}
              {activeView !== "week" ? (
                <Button size="sm" variant="outline" onClick={() => setView("week")}>
                  Show last 7 days
                </Button>
              ) : null}
              {bucket ? (
                <Button size="sm" variant="ghost" onClick={() => setBucket("all")}>
                  All modes
                </Button>
              ) : null}
            </div>
          }
        />
      )}
    </section>
  );
}

function NotSurePanel({
  arrivals,
  onShowToday,
}: {
  arrivals: ReturnType<typeof useArrivalsQuery>;
  onShowToday: () => void;
}) {
  const phase = useDelayedPending(arrivals.isLoading);
  if (phase !== "ready") return <PageSkeleton framed shown={phase === "skeleton"} />;
  if (arrivals.isError) {
    return (
      <PageError
        framed
        title="Couldn't load uncertain emails"
        error={arrivals.error}
        onRetry={() => void arrivals.refetch()}
      />
    );
  }
  const questions = arrivals.data?.not_sure ?? [];
  if (questions.length === 0) {
    return (
      <PageEmpty
        framed
        title="Everything is sorted"
        body="No emails are waiting for your sorting call."
        action={
          <Button size="sm" variant="outline" onClick={onShowToday}>
            View today's arrivals
          </Button>
        }
      />
    );
  }
  return (
    <div className="min-h-0 flex-1 overflow-y-auto px-5 py-4">
      <ModeFrame width="list">
        <NotSureSection questions={questions} hint={arrivals.data?.not_sure_hint ?? undefined} />
      </ModeFrame>
    </div>
  );
}

function CorrectionsPanel({ query }: { query: ReturnType<typeof useCorrectionsQuery> }) {
  const phase = useDelayedPending(query.isLoading);
  const [undoing, setUndoing] = useState<number | null>(null);
  if (phase !== "ready") return <PageSkeleton framed shown={phase === "skeleton"} />;
  if (query.isError) {
    return (
      <PageError
        framed
        title="Couldn't load your corrections"
        error={query.error}
        onRetry={() => void query.refetch()}
      />
    );
  }
  const items = query.data ?? [];
  if (items.length === 0) {
    return (
      <PageEmpty
        framed
        title="Nothing taught yet"
        body="When you move an email or sender to another mode, it appears here so you can review or undo it."
      />
    );
  }
  const undo = async (item: CorrectionData) => {
    if (undoing !== null) return;
    setUndoing(item.id);
    try {
      await reverseMove(item.id);
    } finally {
      setUndoing(null);
    }
  };
  return (
    <div className="min-h-0 flex-1 overflow-y-auto px-5 py-4">
      <ModeFrame width="list">
        <RuledList label="Mode corrections">
          {items.map((item) => {
            const toMode = isMode(item.to_mode as ArrivalBucket)
              ? (item.to_mode as ArrivalBucket)
              : null;
            const undone = Boolean(item.undone_at);
            return (
              <RuledRow
                key={item.id}
                title={
                  <span className="inline-flex flex-wrap items-center gap-1.5">
                    {toMode && isMode(toMode) ? <ModeMark mode={toMode} /> : null}
                    <span>{item.sender_email}</span>
                    <span className="type-meta text-text-3">
                      {modeLabel(item.from_mode)} → {modeLabel(item.to_mode)}
                    </span>
                  </span>
                }
                meta={[
                  item.scope === "sender" ? "All from sender" : "Single email",
                  item.source === "not_sure" ? "Not sure" : null,
                  undone ? "Undone" : null,
                  formatRelative(item.created_at),
                ]
                  .filter(Boolean)
                  .join(" · ")}
                actions={
                  !undone ? (
                    <Button
                      variant="ghost"
                      size="xs"
                      disabled={undoing === item.id}
                      onClick={() => void undo(item)}
                      className="gap-1"
                    >
                      <RotateCcw aria-hidden className="size-3" />
                      Undo
                    </Button>
                  ) : null
                }
              />
            );
          })}
        </RuledList>
      </ModeFrame>
    </div>
  );
}

function ArrivalRows({ items, total }: { items: ArrivalItem[]; total: number }) {
  useKeymapVersion();
  const navigate = useNavigate();
  const [cursor, setCursor] = useState(0);
  const [via, setVia] = useState<LampVia>("key");
  const listRef = useRef<HTMLUListElement>(null);
  const at = Math.min(cursor, items.length - 1);
  const lit = items[at];
  const move = (delta: number) => {
    setVia("key");
    setCursor(Math.min(items.length - 1, Math.max(0, at + delta)));
  };
  useEffect(() => {
    listRef.current?.querySelector(`[data-index="${at}"]`)?.scrollIntoView({ block: "nearest" });
  }, [at]);

  const reason = lit
    ? [
        `went to ${lit.chip.replace(/^→\s*/, "")}`,
        lit.reason && !lit.chip.includes(lit.reason) ? lit.reason : null,
        lit.not_sure ? "not sure" : null,
      ]
        .filter(Boolean)
        .join(" · ")
    : null;
  useLitReason(reason, null, lit?.account_id);
  usePageKeys(items.length > 0 ? ARRIVALS_PAGE_KEYS : []);
  useShortcutScope("arrivals");
  useScopeController("arrivals", {
    down: () => move(1),
    up: () => move(-1),
    open: () => {
      if (lit) void navigate({ to: threadPath(lit) });
    },
    ...moveCommands(() => (lit ? subjectOf(lit) : null)),
  });

  const onPointerSelect = useCallback((index: number) => {
    setVia("pointer");
    setCursor(index);
  }, []);
  const onFocusSelect = useCallback((index: number) => {
    setCursor(index);
  }, []);
  const onMoveItem = useCallback((item: ArrivalItem) => {
    openMovePicker(subjectOf(item));
  }, []);

  const moveShortcut = useMemo(() => shownShortcut("modes.move"), []);

  return (
    <div className="min-h-0 flex-1 overflow-y-auto pb-6">
      <ModeFrame width="list">
        <ul ref={listRef} aria-label="Emails" className="grid grid-cols-[minmax(0,1fr)]">
          {items.map((item, index) => (
            <ArrivalRow
              key={item.message_id}
              item={item}
              index={index}
              lit={index === at}
              via={via}
              moveShortcut={moveShortcut}
              onPointerSelect={onPointerSelect}
              onFocusSelect={onFocusSelect}
              onMove={onMoveItem}
            />
          ))}
        </ul>
        {total > items.length ? (
          <p className="type-meta px-5 pt-3 text-text-3">
            The newest {items.length} of {total}.
          </p>
        ) : null}
      </ModeFrame>
    </div>
  );
}

const ArrivalRow = memo(function ArrivalRow({
  item,
  index,
  lit,
  via,
  moveShortcut,
  onPointerSelect,
  onFocusSelect,
  onMove,
}: {
  item: ArrivalItem;
  index: number;
  lit: boolean;
  via: LampVia;
  moveShortcut: string | undefined;
  onPointerSelect: (index: number) => void;
  onFocusSelect: (index: number) => void;
  onMove: (item: ArrivalItem) => void;
}) {
  return (
    <Row
      accountId={item.account_id}
      data-index={index}
      data-testid="arrival-row"
      aria-current={lit ? "true" : undefined}
      lit={lit}
      via={via}
      unread={item.unread}
      onPointerDownCapture={() => onPointerSelect(index)}
      onFocusCapture={() => onFocusSelect(index)}
      renderMain={(content, className) => (
        <Link to={threadPath(item)} className={className}>
          {content}
        </Link>
      )}
      lead={isMode(item.bucket) ? <ModeMark mode={item.bucket} /> : undefined}
      primary={item.sender_name || item.sender_email}
      secondary={item.subject || "(no subject)"}
      trail={
        <span className="inline-flex items-center gap-1.5">
          {item.not_sure ? <span className="text-text-2">Not sure</span> : null}
          {item.also_todo ? <ModeMark mode="todo" detail="Also in Todos" /> : null}
          {item.also_archive ? <ModeMark mode="archive" detail="Also in Records" /> : null}
          <span>{item.moved ? `${item.chip} (moved)` : item.chip}</span>
        </span>
      }
      time={
        <time dateTime={item.first_seen_at} className="whitespace-nowrap tabular-nums">
          {formatWhen(item.first_seen_at)}
        </time>
      }
      verbs={
        <RowVerb
          keys={moveShortcut}
          label="move"
          ariaLabel={`Move "${item.subject || "(no subject)"}" to another mode`}
          onClick={() => onMove(item)}
        />
      }
    />
  );
});

function threadPath(item: ArrivalItem): string {
  return modeThreadPath(item.bucket, item.thread_id);
}

function subjectOf(item: ArrivalItem) {
  return {
    messageId: item.message_id,
    label: item.subject || "(no subject)",
    senderLabel: item.sender_name || item.sender_email,
    here: isMode(item.bucket) ? item.bucket : undefined,
  };
}
