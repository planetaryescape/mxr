import { useParams } from "@tanstack/react-router";
import { ChevronRight } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import type { LampVia } from "@/components/Row";
import { SectionHeading } from "@/components/SectionHeading";
import { Button } from "@/components/ui/button";
import { PageEmpty, PageError } from "@/components/PageParts";
import { UpdatesSkeleton } from "@/features/modes/ModeSkeletons";
import { FinishingMoment } from "@/features/low-tide/FinishingMoment";
import { useLowTide } from "@/features/low-tide/lowTideMemory";
import { useSettling } from "@/features/modes/settling";
import { NextPlace } from "@/features/modes/NextPlace";
import { useReaderNav } from "@/features/mailbox/readerNav";
import { answerPendingSenderAsk } from "@/features/arrivals/moves";
import { moveCommands, updateMoveSubject } from "@/features/arrivals/moveSubjects";
import { useThreadModesMap } from "@/features/modes/membership";
import { requestRowGists, useGistEpoch } from "@/features/gists/rowGists";
import { PageHint } from "@/features/hints/PageHint";
import { useActiveHintDismiss, useHint } from "@/features/hints/useHint";
import { useModeGuide } from "@/features/modes/api";
import { ModeFrame } from "@/components/ModeFrame";
import { PageFrame } from "@/components/PageFrame";
import { PlaceLayout } from "@/features/places/PlaceLayout";
import { useAdvanceOnRemoval } from "@/hooks/useAdvanceOnRemoval";
import { useDelayedPending } from "@/hooks/useDelayedPending";
import { useSearchParam } from "@/hooks/useSearchParam";
import { useShortcutScope } from "@/hooks/useShortcutScope";
import { plural } from "@/lib/format";
import { inReaderClock } from "@/lib/readerClock";
import { cn } from "@/lib/utils";
import { useScopeController } from "@/lib/keys/controllers";
import { useMailboxPane } from "@/state/mailboxPaneStore";
import { useLitReason } from "@/state/litReasonStore";
import { safeWebUrl } from "@/lib/safeUrl";
import { litRow } from "@/lib/listAdvance";
import { shownShortcut, stripKeys } from "@/lib/actions/definition";
import { usePageKeys } from "@/state/pageKeysStore";
import { useUiPrefs } from "@/state/uiPrefsStore";
import { listMotions } from "@/features/modes/listMotions";
import { useMarkRowSeen } from "@/features/modes/rowSeen";

import {
  useDigest,
  useLatestCode,
  type UpdateLine,
  type UpdateSection,
  type UpdatesDigest,
} from "./api";
import { copyCode, lineSender } from "./copyCode";
import { codeSender, LatestCode } from "./LatestCode";
import { displaySourceName } from "./digestView";
import {
  cutLabel,
  cutLine,
  digestRows,
  firstStaying,
  selectableIds,
  openableLink,
  routineLine,
  SECTION_TITLE,
  canLetGoSource,
  canPinSource,
  canSweepSource,
  canTune,
  gistThread,
  letGoRefusal,
  type SuggestedSetting,
} from "./digestView";
import { LetGoAllDialog, TuneDialog } from "./UpdatesDialogs";
import { UpdateLineRow } from "./UpdateLineRow";
import {
  letGo,
  LET_GO_ASKS_ABOVE,
  letGoSmallSource,
  letGoSource,
  type LetGoSelection,
  needsMe,
  refuse,
  sweepSource,
  togglePinSource,
  tuneSource,
  useUpdatesHidden,
} from "./updatesVerbs";
import { useKeymapVersion } from "@/state/keymapStore";

const UPDATES_LIST_SEARCH = ["row", "peek"] as const;

export function UpdatesRoute() {
  const digest = useDigest();
  const threadIds = useCallback(() => {
    const data = digest.data;
    if (!data) return [];
    const lines = [...data.needs_a_look, ...data.changed, ...data.routine];
    return lines.flatMap((line) => (line.latest_thread_id ? [line.latest_thread_id] : []));
  }, [digest.data]);
  return (
    <PlaceLayout
      basePath="/notices"
      label="Notices"
      threadIds={threadIds}
      keepSearch={UPDATES_LIST_SEARCH}
    >
      <Briefing status={digest} />
    </PlaceLayout>
  );
}

const GIST_REQUEST_DELAY_MS = 150;

const DEFAULT_SUBTITLE = "Notifications gathered twice a day. Read the digest, then let go.";

function Briefing({ status }: { status: ReturnType<typeof useDigest> }) {
  const guide = useModeGuide("updates");
  const phase = useDelayedPending(status.isLoading);
  const data = status.data;
  const subtitle =
    guide.data?.header ?? (phase === "ready" ? data?.header : undefined) ?? DEFAULT_SUBTITLE;
  const plainHeader = <PageFrame title="Notices" purpose={subtitle} />;
  if (phase !== "ready") {
    return (
      <>
        {plainHeader}
        <UpdatesSkeleton shown={phase === "skeleton"} />
      </>
    );
  }
  if (status.isError && !data) {
    return (
      <>
        {plainHeader}
        <PageError
          framed
          title="Couldn't load Notices"
          error={status.error}
          onRetry={() => void status.refetch()}
        />
      </>
    );
  }
  if (data) return <Digest digest={data} subtitle={subtitle} />;
  return plainHeader;
}

function Digest({ digest, subtitle }: { digest: UpdatesDigest; subtitle: string }) {
  useKeymapVersion();
  const latestCode = useLatestCode().data ?? null;
  const account = useUiPrefs((s) => s.accountScope);
  const nav = useReaderNav();
  const params = useParams({ strict: false }) as { threadId?: string };
  const activePane = useMailboxPane((s) => s.activePane);
  const hidden = useUpdatesHidden((s) => s.hidden);
  const leaving = useUpdatesHidden((s) => s.leaving);
  const letGoCounts = useUpdatesHidden((s) => s.letGo);
  const settling = useSettling("updates");
  const [routineOpen, setRoutineOpen] = useState(false);
  const [cursorId, setCursorId] = useSearchParam("row");
  const [peekId, setPeekId] = useSearchParam("peek");
  const [letGoOpen, setLetGoOpen] = useState(false);
  const via = useRef<LampVia>("key");
  const [letGoLineOf, setLetGoLineOf] = useState<UpdateLine | null>(null);
  const [tuning, setTuning] = useState<UpdateLine | null>(null);
  const {
    rows,
    bySection,
    routine,
    shown: totals,
  } = useMemo(
    () => digestRows(digest, { routineOpen, hidden, leaving, letGo: letGoCounts }),
    [digest, routineOpen, hidden, leaving, letGoCounts],
  );
  const memberThreads = useMemo(
    () =>
      [
        ...new Set(
          rows.flatMap((row) => (row.line.latest_thread_id ? [row.line.latest_thread_id] : [])),
        ),
      ].slice(0, 100),
    [rows],
  );
  const memberships = useThreadModesMap(memberThreads).data;
  const gistEpoch = useGistEpoch();
  const gistThreads = useMemo(() => rows.flatMap((row) => gistThread(row.line) ?? []), [rows]);
  useEffect(() => {
    if (gistThreads.length === 0) return;
    const handle = window.setTimeout(() => {
      void requestRowGists(gistThreads, Date.now(), { automated: true });
    }, GIST_REQUEST_DELAY_MS);
    return () => window.clearTimeout(handle);
  }, [gistEpoch, gistThreads]);
  const index = litRow(
    rows.findIndex((row) => row.line.id === cursorId),
    params.threadId
      ? rows.findIndex((row) => row.line.latest_thread_id === params.threadId)
      : undefined,
  );
  const current = rows[index]?.line;
  const lineIds = useMemo(() => selectableIds(rows, leaving), [leaving, rows]);
  const openEmailStays = Boolean(params.threadId && nav?.isHeld?.(params.threadId));
  useAdvanceOnRemoval({
    ids: lineIds,
    selectedId: cursorId,
    onAdvance: (next) => setCursorId(openEmailStays ? null : next),
    onEmpty: () => setCursorId(null),
  });
  const folded = useCallback(
    (id: string | null) =>
      id !== null && !routineOpen && digest.routine.some((line) => line.id === id),
    [digest.routine, routineOpen],
  );
  const linkedLines = useRef([cursorId, peekId]);
  useEffect(() => {
    const linked = linkedLines.current;
    linkedLines.current = [];
    if (linked.some(folded)) setRoutineOpen(true);
  }, [folded]);
  useEffect(() => {
    if (peekId !== null && !folded(peekId) && !rows.some((row) => row.line.id === peekId))
      setPeekId(null);
  }, [folded, rows, peekId, setPeekId]);
  const listRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    listRef.current?.querySelector(`[data-index="${index}"]`)?.scrollIntoView({ block: "nearest" });
  }, [index]);

  const sinceLabel = inReaderClock(digest.since.label, digest.clock_times);
  const hasLines = rows.length > 0 || routine.sources > 0;
  const finished = useLowTide("updates", false, hasLines, { daily: true });
  const emptyTitle =
    (digest.empty_state && inReaderClock(digest.empty_state, digest.clock_times)) ??
    (digest.message_count > 0 ? `The ${cutLabel(digest)} is clear.` : null);
  const firstSuggestion = rows.find((row) => row.line.todo_suggestion && !row.line.in_todo)?.line;
  const firstLine = rows[0]?.line;
  const alone = rows.length === 1;
  const suggestionHint = useHint("updates", "updates.suggestion", {
    ready: Boolean(firstSuggestion) && current !== undefined,
    alone,
  });
  const sourceHint = useHint("updates", "updates.source", {
    ready: Boolean(current && firstLine && canLetGoSource(firstLine)),
    alone,
  });
  const letGoHint = useHint("updates", "updates.let_go", { ready: Boolean(digest.let_go_line) });
  const closeHint = useActiveHintDismiss();
  const hintFor = (line: UpdateLine) => {
    const shown =
      line.id === firstSuggestion?.id && suggestionHint.hint
        ? suggestionHint
        : line.id === firstLine?.id && sourceHint.hint
          ? sourceHint
          : null;
    return shown?.hint ? <PageHint hint={shown.hint} onDismiss={shown.dismiss} /> : null;
  };
  const { dismiss: dismissSuggestionHint } = suggestionHint;
  const { dismiss: dismissSourceHint } = sourceHint;
  const { dismiss: dismissLetGoHint } = letGoHint;

  const select = useCallback(
    (line: UpdateLine) => {
      via.current = "pointer";
      setCursorId(line.id);
    },
    [setCursorId],
  );
  const markRowSeen = useMarkRowSeen("updates");
  const openedThread = useRef<string | undefined>(undefined);
  useEffect(() => {
    if (!params.threadId) {
      openedThread.current = undefined;
      return;
    }
    if (openedThread.current === params.threadId) return;
    const opened = [
      ...digest.needs_a_look,
      ...digest.changed,
      ...digest.routine,
      ...digest.since.lines,
    ].find((line) => line.latest_thread_id === params.threadId);
    if (opened) {
      openedThread.current = params.threadId;
      markRowSeen(opened);
    }
  }, [params.threadId, digest, markRowSeen]);
  const openEmail = useCallback(
    (line: UpdateLine) => {
      if (line.latest_thread_id) {
        openedThread.current = line.latest_thread_id;
        markRowSeen(line);
        nav?.open(line.latest_thread_id);
      }
    },
    [nav, markRowSeen],
  );
  const advancePast = useCallback(
    (line: UpdateLine) => {
      const read = rows.find((row) => row.line.latest_thread_id === params.threadId);
      if (!params.threadId || read?.line.id !== line.id) return;
      const at = rows.findIndex((row) => row.line.id === line.id);
      const next = rows
        .slice(at + 1)
        .concat(rows.slice(0, Math.max(at, 0)))
        .find((row) => row.line.id !== line.id && row.line.latest_thread_id);
      if (next?.line.latest_thread_id) {
        setCursorId(next.line.id);
        nav?.open(next.line.latest_thread_id);
      }
    },
    [nav, params.threadId, rows, setCursorId],
  );
  const letGoLine = useCallback(
    (line: UpdateLine) => {
      if (!canLetGoSource(line)) {
        refuse(letGoRefusal(line));
        return;
      }
      dismissSourceHint();
      const ask = () => {
        setLetGoLineOf(line);
        setLetGoOpen(true);
      };
      if (line.count > LET_GO_ASKS_ABOVE) {
        ask();
        return;
      }
      void letGoSmallSource(line, digest, ask).then((result) => {
        if (result && result.message_count > 0) advancePast(line);
      });
    },
    [advancePast, digest, dismissSourceHint],
  );
  const needs = useCallback(
    (line: UpdateLine) => {
      dismissSuggestionHint();
      void needsMe(line);
    },
    [dismissSuggestionHint],
  );
  const tune = useCallback((line: UpdateLine) => {
    if (canTune(line)) setTuning(line);
    else refuse({ title: "A parcel has no settings to change" });
  }, []);
  const sweep = useCallback((line: UpdateLine) => {
    if (canSweepSource(line)) sweepSource(line);
    else refuse({ title: "This notice has no sender to sweep" });
  }, []);
  const pin = useCallback((line: UpdateLine) => {
    if (canPinSource(line)) void togglePinSource(line);
    else refuse({ title: "This notice has no email to pin" });
  }, []);
  const tuneTo = useCallback(
    (line: UpdateLine, setting: SuggestedSetting) => void tuneSource(line, setting),
    [],
  );
  const commitLetGoAll = (selection: LetGoSelection) => {
    if (letGoLineOf) {
      void letGoSource(letGoLineOf, digest, selection);
      advancePast(letGoLineOf);
      return;
    }
    if (!routineOpen) useUpdatesHidden.getState().hide(digest.routine.map((line) => line.id));
    void letGo(
      { account, cut: digest.cut.at, selection },
      [...digest.needs_a_look, ...digest.changed, ...digest.routine].map((line) => line.id),
    );
  };

  const peekRef = useRef(peekId);
  peekRef.current = peekId;
  const togglePeek = useCallback(
    (line: UpdateLine) => setPeekId(peekRef.current === line.id ? null : line.id),
    [setPeekId],
  );
  const move = (delta: number) => {
    const next = rows[Math.min(rows.length - 1, Math.max(0, index + delta))];
    if (!next) return;
    via.current = "key";
    setCursorId(next.line.id);
  };
  useLitReason(
    current ? inReaderClock(current.why, current.clock_times) : undefined,
    null,
    current?.account_id,
  );
  usePageKeys(
    current && (!params.threadId || activePane !== "reader")
      ? stripKeys("updates", current.code || latestCode ? [] : ["updates.copy-code"])
      : [],
  );
  useShortcutScope("updates", !params.threadId || activePane !== "reader");
  useScopeController("updates", {
    down: () => move(1),
    up: () => move(-1),
    ...listMotions(move),
    expand: routine.sources > 0 ? () => setRoutineOpen(true) : undefined,
    letGoAll: digest.let_go_line
      ? () => {
          dismissLetGoHint();
          setLetGoLineOf(null);
          setLetGoOpen(true);
        }
      : undefined,
    letGoSource: () => {
      const { leaving: going, hidden: gone } = useUpdatesHidden.getState();
      const line = firstStaying(rows, index, (id) => going.has(id) || gone.has(id));
      if (line) letGoLine(line);
    },
    needsMe: () => current && !current.in_todo && needs(current),
    tune: () => {
      if (answerPendingSenderAsk()) return;
      if (current) tune(current);
    },
    sweep: () => current && sweep(current),
    pin: () => current && pin(current),
    link: () => {
      const link = current && openableLink(current);
      const safe = link ? safeWebUrl(link.url) : null;
      if (safe) window.open(safe, "_blank", "noopener,noreferrer");
    },
    openEmail: () => current && openEmail(current),
    copyCode: current?.code
      ? () =>
          current.code &&
          copyCode(
            current.code,
            lineSender(displaySourceName(current.source_name), current.sender_email),
          )
      : latestCode
        ? () => copyCode(latestCode.code, codeSender(latestCode))
        : undefined,
    peek: () => current && togglePeek(current),
    moveToMode: moveCommands(() => (current ? updateMoveSubject(current) : null)).moveToMode,
    closeHint: () => {
      if (peekId !== null) setPeekId(null);
      else closeHint?.();
    },
  });

  const section = (name: UpdateSection) => {
    const sectionRows = bySection[name];
    if (name === "routine") {
      if (routine.sources === 0) return null;
      if (!routineOpen) {
        return (
          <button
            type="button"
            data-testid="updates-routine-toggle"
            aria-expanded={false}
            onClick={() => setRoutineOpen(true)}
            className="type-eyebrow mx-5 mb-1 mt-4 flex items-center gap-2 text-text-3 hover:text-text-1 focus-visible:text-text-1"
          >
            {routineLine(routine)}
            <ChevronRight aria-hidden className="size-3.5" />
          </button>
        );
      }
    }
    if (sectionRows.length === 0) return null;
    return (
      <section key={name} aria-labelledby={`updates-${name}`} data-testid={`updates-${name}`}>
        {name === "routine" ? (
          <SectionHeading id={`updates-${name}`} className="mx-5 mb-1 mt-4">
            {routineLine(routine)}
          </SectionHeading>
        ) : (
          <SectionHeading
            id={`updates-${name}`}
            className="mx-5 mb-1 mt-4"
            count={sectionRows.length}
          >
            {SECTION_TITLE[name]}
          </SectionHeading>
        )}
        <ul className="grid grid-cols-[minmax(0,1fr)] gap-0.5">
          {sectionRows.map((row) => (
            <UpdateLineRow
              key={row.line.id}
              line={row.line}
              index={row.index}
              lit={row.index === index}
              via={via.current}
              peeked={peekId === row.line.id}
              modes={
                row.line.latest_thread_id ? memberships?.get(row.line.latest_thread_id) : undefined
              }
              onSelect={select}
              onLetGo={letGoLine}
              onNeedsMe={needs}
              onTune={tune}
              onOpenEmail={openEmail}
              onTuneTo={tuneTo}
              onSweep={sweep}
              onPin={pin}
              onTogglePeek={togglePeek}
              hint={hintFor(row.line)}
            />
          ))}
        </ul>
      </section>
    );
  };

  return (
    <>
      <PageFrame
        title="Notices"
        purpose={subtitle}
        freshness={cutLabel(digest)}
        primary={
          digest.let_go_line && hasLines ? (
            <Button
              size="sm"
              variant="ghost"
              className="text-text-2"
              data-testid="updates-let-go-all"
              aria-keyshortcuts={shownShortcut("updates.let-go-all")}
              onClick={() => {
                dismissLetGoHint();
                setLetGoLineOf(null);
                setLetGoOpen(true);
              }}
            >
              Let go of all
            </Button>
          ) : null
        }
      />
      <div ref={listRef} className="min-h-0 flex-1 overflow-y-auto pb-6">
        <ModeFrame>
          {hasLines ? (
            <p
              data-testid="updates-cut"
              aria-busy={settling["aria-busy"]}
              className={cn(
                "type-meta mx-5 mt-3 text-text-2",
                settling.className,
                totals.sources === 0 && "invisible",
              )}
            >
              {cutLine(totals)}
            </p>
          ) : null}
          {latestCode ? <LatestCode code={latestCode} /> : null}
          {letGoHint.hint ? (
            <PageHint className="mx-5" hint={letGoHint.hint} onDismiss={dismissLetGoHint} />
          ) : null}

          {!hasLines ? (
            emptyTitle ? (
              <div className="mx-5 mt-6">
                <PageEmpty
                  glyph={finished ? undefined : "updates"}
                  moment={finished ? <FinishingMoment /> : undefined}
                  title={emptyTitle}
                  body={
                    <>
                      {digest.muted_total > 0
                        ? `${plural(digest.muted_total, "source")} muted.`
                        : null}
                      <NextPlace current="updates" />
                    </>
                  }
                />
              </div>
            ) : null
          ) : (
            <div>
              {section("needs_a_look")}
              {section("changed")}
              {section("routine")}
            </div>
          )}

          {digest.hidden_line ? (
            <p data-testid="updates-hidden" className="mx-5 mt-4 text-xs text-muted-foreground">
              {digest.hidden_line}
            </p>
          ) : null}
          {digest.since.message_count > 0 ? (
            <section
              aria-label={sinceLabel}
              data-testid="updates-since"
              className="mx-5 mt-5 border-t border-dashed border-border pt-2 text-xs text-muted-foreground"
            >
              <details className="group/since">
                <summary className="flex cursor-pointer list-none flex-wrap items-baseline justify-between gap-2 hover:text-foreground">
                  <span>{sinceLabel}</span>
                  <span className="tabular-nums">{digest.since.message_count} so far</span>
                </summary>
                <ul className="mt-2 space-y-1">
                  {digest.since.lines.map((line) => (
                    <li key={line.id}>
                      <button
                        type="button"
                        onClick={() => openEmail(line)}
                        disabled={!line.latest_thread_id}
                        className="flex w-full items-baseline justify-between gap-2 rounded px-1 py-1 text-left text-foreground/90 hover:bg-ink-fill/50 disabled:opacity-60"
                      >
                        <span className="min-w-0 truncate">
                          <span className="font-medium">{displaySourceName(line.source_name)}</span>
                          {line.count > 1 ? ` (${line.count})` : ""}
                          {line.fact ? ` · ${line.fact}` : ""}
                        </span>
                      </button>
                    </li>
                  ))}
                </ul>
              </details>
            </section>
          ) : null}
          {digest.expired_line ? (
            <p data-testid="updates-expired" className="mx-5 mt-4 text-xs text-muted-foreground">
              {digest.expired_line}
            </p>
          ) : null}

          <LetGoAllDialog
            open={letGoOpen}
            onOpenChange={(open) => {
              setLetGoOpen(open);
              if (!open) setLetGoLineOf(null);
            }}
            account={account}
            cut={digest.cut.at}
            source={letGoLineOf}
            onConfirm={commitLetGoAll}
          />
          <TuneDialog
            line={tuning}
            onOpenChange={(open) => !open && setTuning(null)}
            onChoose={(line, setting) => void tuneSource(line, setting)}
          />
        </ModeFrame>
      </div>
    </>
  );
}
