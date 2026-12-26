import { useQueryClient } from "@tanstack/react-query";
import { ActionKey } from "@/components/ActionKey";
import { Link, useNavigate } from "@tanstack/react-router";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";

import { ModeColumns, ModeFrame } from "@/components/ModeFrame";
import { PageFrame } from "@/components/PageFrame";
import { ArrivalsSection } from "@/features/arrivals/ArrivalsLine";
import { moveCommands, nowMoveSubject } from "@/features/arrivals/moveSubjects";
import { replyIntent, useComposeUi } from "@/features/compose/composeUiStore";
import { sayNoLetter } from "@/features/compose/noLetter";
import { FinishingMoment } from "@/features/low-tide/FinishingMoment";
import { useLowTide } from "@/features/low-tide/lowTideMemory";
import { PageEmpty, PageError } from "@/components/PageParts";
import { NowSkeleton } from "@/features/modes/ModeSkeletons";
import { PageHint } from "@/features/hints/PageHint";
import { withDoneHereHint } from "@/features/hints/doneHereHint";
import { useActiveHintDismiss, useHint } from "@/features/hints/useHint";
import { useModeGuide, type ModeGuide } from "@/features/modes/api";
import { useThreadModesMap } from "@/features/modes/membership";
import { newSenderNote } from "@/features/modes/NewSenderChips";
import { useSettling } from "@/features/modes/settling";
import { itemName } from "@/features/mail-actions/undoNotice";
import { doneNotice, markModeDone, NONE_HIDDEN, useModeDone } from "@/features/modes/modeDone";
import { useAdvanceOnRemoval } from "@/hooks/useAdvanceOnRemoval";
import { tickOff } from "@/features/todo/todoVerbs";
import { useDelayedPending } from "@/hooks/useDelayedPending";
import { useSearchParam } from "@/hooks/useSearchParam";
import { useShortcutScope } from "@/hooks/useShortcutScope";
import { useScopeController } from "@/lib/keys/controllers";
import { inReaderClock } from "@/lib/readerClock";
import type { LampVia } from "@/components/Row";
import { openMailDialog } from "@/features/mail-actions/mailDialogStore";
import { messageNotNow } from "@/features/mail-actions/notNow";
import { refuseWhileDaemonDown } from "@/lib/daemonAvailability";
import { useLitReason } from "@/state/litReasonStore";
import { stripKeys } from "@/lib/actions/definition";
import { usePageKeys } from "@/state/pageKeysStore";
import { rowPerson } from "@/features/desk/deskCopy";

import { NOW_KEY, dismissBreakthrough, useNowQuery, type Now } from "./api";
import { LetGoDigestDialog } from "./LetGoDigestDialog";
import {
  itemTarget,
  litIndex,
  nowItems,
  type CardItem,
  type NowItem,
  nowRowAccount,
  type PersonItem,
  type PickItem,
  type TodoItem,
} from "./nowItems";
import { PersonRow, ReadingRow, TodoRow, UpdatesRow } from "./NowRows";
import { SectionHeading } from "@/components/SectionHeading";
import { listMotions } from "@/features/modes/listMotions";
import { useKeymapVersion } from "@/state/keymapStore";

const MORE_LINK = "hover:text-text-1 hover:underline pointer-coarse:leading-[44px]";

const FOLD_MS = 120;

function reasonOf(item: NowItem | undefined): string | null {
  switch (item?.kind) {
    case "person":
      return item.person.why;
    case "todo":
      return inReaderClock(item.todo.why, item.todo.todo.clock_times);
    case "reading":
      return item.pick.why;
    default:
      return null;
  }
}

function keysOf(item: NowItem | undefined): readonly string[] {
  switch (item?.kind) {
    case "person":
      return stripKeys("now.person");
    case "updates":
      return stripKeys("now.updates");
    case "todo":
    case "reading":
      return stripKeys("now.item");
    default:
      return [];
  }
}

export function NowRoute() {
  const now = useNowQuery();
  const guide = useModeGuide("now");
  const phase = useDelayedPending(now.isLoading);
  return (
    <section
      aria-label="Now"
      data-mode-pane=""
      tabIndex={-1}
      className="mode-page flex min-h-0 min-w-0 flex-1 flex-col bg-background outline-none"
    >
      <NowHeader now={phase === "ready" ? now.data : undefined} guide={guide.data} />
      {phase !== "ready" ? (
        <NowSkeleton shown={phase === "skeleton"} />
      ) : now.isError && !now.data ? (
        <PageError
          framed
          title="Couldn't load Now"
          error={now.error}
          onRetry={() => void now.refetch()}
        />
      ) : now.data ? (
        <NowBody now={now.data} />
      ) : null}
    </section>
  );
}

function NowHeader({ now, guide }: { now?: Now; guide?: ModeGuide }) {
  const headline = now && now.item_count > 0 ? now.headline : null;
  const settling = useSettling("now");
  return (
    <PageFrame
      width="focus"
      title="Now"
      purpose={
        headline ? (
          <span data-testid="now-headline" {...settling}>
            {headline}
          </span>
        ) : (
          (guide?.header ?? now?.header)
        )
      }
    />
  );
}

function NowBody({ now }: { now: Now }) {
  useKeymapVersion();
  const navigate = useNavigate();
  const hidden = useModeDone((s) => s.hidden);
  const items = useMemo(() => nowItems(now, hidden), [hidden, now]);
  const finished = useLowTide("now", !now.first_run.complete, items.length > 0, { daily: true });
  const everyItem = useMemo(() => nowItems(now, NONE_HIDDEN), [now]);
  const [cursorKey, setCursorKey] = useSearchParam("row");
  const [letGo, setLetGo] = useState(false);
  const index = litIndex(items, cursorKey);
  const current: NowItem | undefined = items[index];
  const via = useRef<LampVia>("key");
  const [folding, setFolding] = useState<ReadonlySet<string>>(new Set());
  const fold = useCallback((key: string) => {
    if (document.documentElement.dataset.motion === "reduced") return;
    setFolding((open) => new Set(open).add(key));
    window.setTimeout(
      () =>
        setFolding((open) => {
          const next = new Set(open);
          next.delete(key);
          return next;
        }),
      FOLD_MS + 20,
    );
  }, []);
  const itemKeys = useMemo(() => items.map((item) => item.key), [items]);
  useAdvanceOnRemoval({
    ids: itemKeys,
    selectedId: cursorKey,
    onAdvance: (next) => setCursorKey(next),
    onEmpty: () => setCursorKey(null),
  });
  const listRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    listRef.current?.querySelector(`[data-focused="true"]`)?.scrollIntoView({ block: "nearest" });
  }, [current?.key]);

  const threadIds = useMemo(
    () => everyItem.flatMap((item) => ("threadId" in item && item.threadId ? [item.threadId] : [])),
    [everyItem],
  );
  const memberships = useThreadModesMap(threadIds).data;

  const firstWhy = items.find((item) => item.kind !== "updates");
  const fromMode = useHint("now", "now.from_mode", {
    ready: firstWhy !== undefined,
    alone: items.length === 1,
  });
  const letGoHint = useHint("now", "updates.let_go", {
    ready: current?.kind === "updates",
  });
  const { dismiss: dismissFromMode } = fromMode;
  const { dismiss: dismissLetGo } = letGoHint;
  const closeHint = useActiveHintDismiss();

  const open = useCallback(
    (item: NowItem, options?: { email?: boolean }) => {
      dismissFromMode();
      setCursorKey(item.key);
      void navigate(itemTarget(item, options) as { to: string });
    },
    [dismissFromMode, navigate, setCursorKey],
  );
  const done = useCallback(
    (item: NowItem, how: LampVia) => {
      dismissFromMode();
      via.current = how;
      if (how === "pointer" && item.kind !== "updates") fold(item.key);
      switch (item.kind) {
        case "person": {
          const name = itemName(item.person.row.subject, rowPerson(item.person.row));
          void markModeDone("messages", [item.threadId], {
            name,
            message: withDoneHereHint((outcomes) => doneNotice(outcomes, name)),
          });
          return;
        }
        case "todo":
          void tickOff(item.todo.todo);
          return;
        case "reading":
          void markModeDone("reading", [item.threadId], {
            name: itemName(item.pick.subject, item.pick.sender_name),
          });
          return;
        case "updates":
          dismissLetGo();
          setLetGo(true);
      }
    },
    [dismissFromMode, dismissLetGo, fold],
  );
  const reply = useCallback((item: NowItem, mode: "single" | "all" | "forward" = "single") => {
    if (item.kind !== "person") {
      sayNoLetter(mode);
      return;
    }
    useComposeUi.getState().openCompose(replyIntent(item.person.row.message_id, mode), "overlay");
  }, []);
  const makeTodo = useCallback((item: NowItem) => {
    if (item.kind !== "person" && item.kind !== "reading") return;
    if (refuseWhileDaemonDown("add a to-do")) return;
    if (item.kind === "person") {
      const first = rowPerson(item.person.row).split(/\s+/)[0];
      openMailDialog({
        kind: "todo-make",
        messageId: item.person.row.message_id,
        suggestion: first ? `Reply to ${first}` : "",
        subject: item.person.row.subject,
      });
      return;
    }
    openMailDialog({
      kind: "todo-make",
      messageId: item.pick.message_id,
      suggestion: "",
      subject: item.pick.subject,
    });
  }, []);
  const select = useCallback(
    (item: NowItem, how: LampVia) => {
      via.current = how;
      setCursorKey(item.key);
    },
    [setCursorKey],
  );
  const notNow = useCallback((item: NowItem) => {
    const subject = nowMoveSubject(item);
    if (!subject) {
      toast.info("This row has no single email to put off");
      return;
    }
    if (refuseWhileDaemonDown("snooze")) return;
    openMailDialog({
      kind: "not-now",
      picker: messageNotNow({
        messageIds: [subject.messageId],
        replyLaterId: item.kind === "person" ? subject.messageId : undefined,
        subject: subject.label,
      }),
    });
  }, []);
  const openFromRow = useCallback((item: NowItem) => open(item), [open]);
  const letGoDigest = useCallback(() => {
    dismissLetGo();
    setLetGo(true);
  }, [dismissLetGo]);

  const move = (delta: number) => {
    const next = items[Math.min(items.length - 1, Math.max(0, index + delta))];
    if (!next) return;
    via.current = "key";
    setCursorKey(next.key);
  };
  const litPerson = current?.kind === "person" ? current : null;
  const litSender = litPerson?.person.new_sender;
  useLitReason(
    reasonOf(current),
    litSender ? newSenderNote() : null,
    current ? nowRowAccount(current) : undefined,
  );
  usePageKeys(keysOf(current));
  useShortcutScope("now", true);
  useScopeController("now", {
    down: () => move(1),
    up: () => move(-1),
    ...listMotions(move),
    open: () => current && open(current),
    openEmail: () => current && current.kind !== "updates" && open(current, { email: true }),
    done: () => current && done(current, "key"),
    reply: () => current && reply(current),
    replyAll: () => current && reply(current, "all"),
    forward: () => current && reply(current, "forward"),
    makeTodo: () => current && makeTodo(current),
    snooze: () => current && notNow(current),
    letGoDigest: now.updates ? letGoDigest : undefined,
    closeHint,
    ...moveCommands(() => (current ? nowMoveSubject(current) : null)),
  });

  const queryClient = useQueryClient();
  const breakthroughs = now.breakthroughs ?? [];
  const unaccounted = now.unaccounted ?? null;

  if (items.length === 0 && breakthroughs.length === 0) {
    return <NowEmpty now={now} finished={finished} />;
  }

  const position = new Map(everyItem.map((item, at) => [item.key, at]));
  const liveKeys = new Set(itemKeys);
  const shown = everyItem.filter((item) => liveKeys.has(item.key) || folding.has(item.key));
  const hintFor = (item: NowItem) => {
    const active =
      item.key === firstWhy?.key && fromMode.hint
        ? fromMode
        : item.kind === "updates" && letGoHint.hint
          ? letGoHint
          : null;
    return active?.hint ? <PageHint hint={active.hint} onDismiss={active.dismiss} /> : undefined;
  };
  const rowState = (item: NowItem) => ({
    index: position.get(item.key) ?? 0,
    lit: item.key === current?.key,
    via: via.current,
    leaving: !liveKeys.has(item.key),
    onSelect: select,
    onOpen: openFromRow,
    onDone: done,
    hint: hintFor(item),
  });
  const people = shown.filter((item): item is PersonItem => item.kind === "person");
  const due = shown.filter((item): item is TodoItem => item.kind === "todo");
  const card = shown.find((item): item is CardItem => item.kind === "updates");
  const pick = shown.find((item): item is PickItem => item.kind === "reading");

  return (
    <div ref={listRef} className="min-h-0 flex-1 overflow-y-auto pb-6">
      <ModeFrame width="focus">
        {!now.first_run.complete ? (
          <p data-testid="now-first-run" className="mx-5 mt-3 text-sm text-muted-foreground">
            Sorting your mail, newest first. Now fills in within a few minutes.
          </p>
        ) : null}
        {breakthroughs.length > 0 ? (
          <section aria-labelledby="now-breakthrough" data-testid="now-section-breakthrough">
            <SectionHeading
              id="now-breakthrough"
              className="mx-5 mb-1 mt-4"
              count={Math.max(breakthroughs.length, now.breakthrough_total ?? 0)}
            >
              Needs attention
            </SectionHeading>
            <ul className="mx-2 mb-2 grid gap-0.5">
              {breakthroughs.map((item) => {
                const who = item.sender_name || item.sender_email;
                return (
                  <li
                    key={item.message_id}
                    className="flex items-start justify-between gap-2 rounded-lg hover:bg-subtle"
                  >
                    <Link
                      to="/m/$mailbox/$threadId"
                      params={{ mailbox: "inbox", threadId: item.thread_id }}
                      className="flex min-w-0 flex-1 items-start justify-between gap-3 px-3 py-2"
                    >
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-2">
                          <span className="truncate text-sm font-semibold text-text-1">{who}</span>
                          <span className="type-meta shrink-0 font-medium text-cue">
                            {item.level === "urgent" ? "Urgent" : "Important"}
                          </span>
                        </div>
                        <p className="truncate text-sm text-text-1">{item.subject}</p>
                        <p className="type-meta mt-0.5 text-text-2">{item.why}</p>
                      </div>
                    </Link>
                    <button
                      type="button"
                      onClick={() => {
                        void dismissBreakthrough(item.message_id, item.thread_id).then(() =>
                          queryClient.invalidateQueries({ queryKey: NOW_KEY }),
                        );
                      }}
                      className="type-meta mr-2.5 mt-2.5 shrink-0 rounded px-2 py-1 text-text-2 hover:bg-ink-fill hover:text-text-1"
                    >
                      Dismiss
                    </button>
                  </li>
                );
              })}
            </ul>
          </section>
        ) : null}
        <ModeColumns split={(people.length > 0 || due.length > 0) && Boolean(card || pick)}>
          <div className="min-w-0">
            {people.length > 0 ? (
              <section aria-labelledby="now-people" data-testid="now-section-people">
                <SectionHeading id="now-people" className="mx-5 mb-1 mt-4">
                  People
                  {now.people.more_line ? (
                    <>
                      {" · "}
                      <Link to="/messages" data-testid="now-more" className={MORE_LINK}>
                        {now.people.more_line}
                      </Link>
                    </>
                  ) : null}
                </SectionHeading>
                {now.people.overload_line ? (
                  <p data-testid="now-overload" className="type-body mx-5 mb-1 text-text-2">
                    {now.people.overload_line}
                  </p>
                ) : null}
                <ul className="grid grid-cols-[minmax(0,1fr)]">
                  {people.map((item) => (
                    <PersonRow
                      key={item.key}
                      item={item}
                      modes={memberships?.get(item.threadId)}
                      onReply={reply}
                      {...rowState(item)}
                    />
                  ))}
                </ul>
              </section>
            ) : null}
            {due.length > 0 ? (
              <section aria-labelledby="now-due" data-testid="now-section-due">
                <SectionHeading id="now-due" className="mx-5 mb-1 mt-4">
                  Due soon
                  {now.due_soon.more_line ? (
                    <>
                      {" · "}
                      <Link to="/todos" data-testid="now-more" className={MORE_LINK}>
                        {now.due_soon.more_line}
                      </Link>
                    </>
                  ) : null}
                </SectionHeading>
                <ul className="grid grid-cols-[minmax(0,1fr)]">
                  {due.map((item) => (
                    <TodoRow
                      key={item.key}
                      item={item}
                      modes={item.threadId ? memberships?.get(item.threadId) : undefined}
                      {...rowState(item)}
                    />
                  ))}
                </ul>
              </section>
            ) : null}
          </div>
          <div className="min-w-0">
            {card ? (
              <section aria-labelledby="now-updates" data-testid="now-section-updates">
                <SectionHeading id="now-updates" className="mx-5 mb-1 mt-4">
                  Notices
                </SectionHeading>
                <ul className="grid grid-cols-[minmax(0,1fr)]">
                  <UpdatesRow item={card} onLetGo={letGoDigest} {...rowState(card)} />
                </ul>
              </section>
            ) : null}
            {pick ? (
              <section aria-labelledby="now-reading" data-testid="now-section-reading">
                <SectionHeading id="now-reading" className="mx-5 mb-1 mt-4">
                  For tonight
                </SectionHeading>
                <ul className="grid grid-cols-[minmax(0,1fr)]">
                  <ReadingRow
                    item={pick}
                    modes={memberships?.get(pick.threadId)}
                    {...rowState(pick)}
                  />
                </ul>
              </section>
            ) : null}
          </div>
        </ModeColumns>
        <ArrivalsSection nowWaiting />
        {now.not_now ? (
          <p data-testid="now-not-now" className="type-meta mx-5 mt-5 text-text-3">
            <Link to="/newsletters" className="hover:text-text-1 hover:underline">
              {now.not_now}
            </Link>
          </p>
        ) : null}
        {unaccounted && unaccounted.unread_count > 0 ? (
          <p data-testid="now-unaccounted" className="type-meta mx-5 mt-3 text-text-2">
            <Link
              to="/m/$mailbox"
              params={{ mailbox: "inbox" }}
              className="inline-flex items-center hover:text-text-1 hover:underline pointer-coarse:min-h-11"
            >
              {unaccounted.unread_count} more unread in Inbox
              {unaccounted.sample_senders && unaccounted.sample_senders.length > 0
                ? ` (${unaccounted.sample_senders.join(", ")})`
                : ""}
            </Link>
          </p>
        ) : null}
      </ModeFrame>
      {now.updates ? (
        <LetGoDigestDialog card={now.updates} open={letGo} onOpenChange={setLetGo} />
      ) : null}
    </div>
  );
}

function NowEmpty({ now, finished }: { now: Now; finished: boolean }) {
  const emptyState = now.empty_state ? inReaderClock(now.empty_state, now.clock_times) : undefined;
  if (!now.first_run.complete) {
    return <PageEmpty framed glyph="now" title="Sorting your mail" body={emptyState} />;
  }
  const unaccounted = now.unaccounted;
  return (
    <div className="min-h-0 flex-1 overflow-y-auto pb-6">
      <PageEmpty
        framed
        glyph={finished ? undefined : "now"}
        moment={finished ? <FinishingMoment /> : undefined}
        title={emptyState ?? "Clear."}
        body={
          <>
            {unaccounted && unaccounted.unread_count > 0 ? (
              <>
                <Link
                  to="/m/$mailbox"
                  params={{ mailbox: "inbox" }}
                  className="underline hover:text-text-1"
                >
                  {unaccounted.unread_count} other unread{" "}
                  {unaccounted.unread_count === 1 ? "email waits" : "emails wait"} in Inbox
                </Link>
                {unaccounted.sample_senders && unaccounted.sample_senders.length > 0
                  ? ` (${unaccounted.sample_senders.join(", ")}). `
                  : ". "}
              </>
            ) : (
              <>
                New mail still arrives in the inbox: <ActionKey id="nav.inbox" />.
              </>
            )}
          </>
        }
      />
      <ModeFrame width="focus">
        <ArrivalsSection nowWaiting={false} />
      </ModeFrame>
    </div>
  );
}
