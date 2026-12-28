import { Link } from "@tanstack/react-router";
import { Bell, Newspaper } from "lucide-react";
import { memo, type ReactNode } from "react";

import { Avatar } from "@/components/Avatar";
import { ModeMarks, NewMark } from "@/components/ModeMark";
import { Row, RowVerb, type LampVia } from "@/components/Row";
import { Tip } from "@/components/Tip";
import { useRowAccountMark } from "@/features/accounts/useAccountIdentities";
import { rowAge, rowPerson } from "@/features/desk/deskCopy";
import { waitLabel } from "@/features/messages/messagesView";
import { dueFace, URGENCY_CLASS, type Urgency } from "@/features/todo/todoFacts";
import { rowParty } from "@/features/todo/todoRows";
import { otherModes, type ThreadModes } from "@/features/modes/membership";
import { NewSenderChips } from "@/features/modes/NewSenderChips";
import type { UpdateLine } from "@/features/updates/api";
import { displaySourceName, splitSourceName } from "@/features/updates/digestView";
import { inReaderClock } from "@/lib/readerClock";
import { useClockLabel } from "@/lib/minuteClock";
import { shownShortcut, withKey } from "@/lib/actions/definition";
import { cn } from "@/lib/utils";

import { itemTarget, nowRowAccount, sinceLabel, type NowItem } from "./nowItems";
import { useKeymapVersion } from "@/state/keymapStore";

type Person = Extract<NowItem, { kind: "person" }>;
type Due = Extract<NowItem, { kind: "todo" }>;
type Card = Extract<NowItem, { kind: "updates" }>;
type Pick = Extract<NowItem, { kind: "reading" }>;

interface RowState {
  index: number;
  lit: boolean;
  via: LampVia;
  leaving: boolean;
  onSelect: (item: NowItem, via: LampVia) => void;
  onOpen: (item: NowItem) => void;
  onDone: (item: NowItem, via: LampVia) => void;
  hint?: ReactNode;
}

function NowRow({
  item,
  state,
  prefix,
  detail,
  lead,
  leadControl,
  primary,
  secondary,
  trail,
  time,
  verbs,
  verbsKeepPlace,
  unread,
}: {
  item: NowItem;
  state: RowState;
  prefix: string;
  detail?: string;
  lead?: ReactNode;
  leadControl?: boolean;
  primary: ReactNode;
  secondary?: ReactNode;
  trail?: ReactNode;
  time?: ReactNode;
  verbs?: ReactNode;
  verbsKeepPlace?: boolean;
  unread?: boolean;
}) {
  const mark = useRowAccountMark(nowRowAccount(item));
  return (
    <Row
      accountId={nowRowAccount(item)}
      data-index={state.index}
      data-testid="now-row"
      data-kind={item.kind}
      data-focused={state.lit ? "true" : undefined}
      lit={state.lit}
      via={state.via}
      leaving={state.leaving}
      unread={unread}
      hint={state.hint}
      lead={lead}
      leadControl={leadControl}
      primary={primary}
      secondary={secondary}
      trail={trail}
      time={time}
      verbs={verbs}
      verbsKeepPlace={verbsKeepPlace}
      wrap
      onClick={() => state.onSelect(item, "pointer")}
      renderMain={(content, className) => (
        <Link
          // SAFETY: Now items only ever target static routes, which the router accepts as a `to` string.
          {...(itemTarget(item) as { to: string })}
          data-testid="now-open"
          onFocus={() => state.onSelect(item, "key")}
          onClick={() => state.onSelect(item, "pointer")}
          className={cn(className, "focus-visible:ring-2 focus-visible:ring-signal")}
        >
          <span className="sr-only">{prefix}:</span> {content}
          {detail ? <span className="sr-only">. {detail}</span> : null}
          {mark ? <span className="sr-only">, {mark.name}</span> : null}
        </Link>
      )}
    />
  );
}

function marksOf(modes: ThreadModes | undefined, here: "messages" | "todo" | "reading") {
  return otherModes(modes, here);
}

export const PersonRow = memo(function PersonRow({
  item,
  modes,
  onReply,
  ...state
}: RowState & {
  item: Person;
  modes?: ThreadModes;
  onReply: (item: NowItem) => void;
}) {
  useKeymapVersion();
  const row = item.person.row;
  const who = rowPerson(row);
  const age = useClockLabel((now) =>
    row.lane === "due" ? rowAge(row, now).label : waitLabel(row.since, now),
  );
  const subject = row.subject.trim();
  const newSender = item.person.new_sender;
  return (
    <NowRow
      item={item}
      state={state}
      prefix="Open in Messages"
      detail={item.person.why}
      unread={row.unread}
      lead={<Avatar name={who} size="lg" />}
      primary={
        <>
          <span title={row.counterparty_email}>{who}</span>
          {newSender ? <NewMark className="ml-2" /> : null}
        </>
      }
      secondary={subject || undefined}
      trail={<ModeMarks modes={marksOf(modes, "messages")} />}
      time={
        <time dateTime={row.since} className="whitespace-nowrap tabular-nums">
          {age}
        </time>
      }
      verbs={
        newSender ? (
          <NewSenderChips question={newSender} label={who} />
        ) : (
          <>
            <RowVerb
              keys={shownShortcut("now.reply")}
              label="reply"
              ariaLabel={`Reply to ${who}`}
              testId="now-reply"
              onClick={() => onReply(item)}
            />
            <RowVerb
              keys={shownShortcut("now.done")}
              label="done here"
              ariaLabel={withKey("Done here, in Messages", "now.done")}
              testId="now-done"
              onClick={() => state.onDone(item, "pointer")}
            />
          </>
        )
      }
    />
  );
});

export const TodoRow = memo(function TodoRow({
  item,
  modes,
  ...state
}: RowState & { item: Due; modes?: ThreadModes }) {
  useKeymapVersion();
  const todo = item.todo.todo;
  const whenLabel = inReaderClock(todo.when_label, todo.clock_times);
  const [urgency, dueText] = useClockLabel((now) => {
    const due = dueFace(todo, now);
    return `${due.urgency}|${due.text}`;
  }).split("|") as [Urgency, string];
  return (
    <NowRow
      item={item}
      state={state}
      prefix="Open in Todos"
      detail={`${whenLabel}. ${inReaderClock(item.todo.why, todo.clock_times)}`}
      leadControl
      lead={
        <Tip label={withKey("Tick off", "now.done")}>
          <button
            type="button"
            data-testid="now-tick"
            aria-label={`Tick off ${todo.title}`}
            onClick={(event) => {
              event.stopPropagation();
              state.onDone(item, "pointer");
            }}
            className={cn(
              "grid size-4 shrink-0 place-items-center rounded-sm border focus-visible:border-signal",
              todo.overdue
                ? "border-danger/70 hover:border-danger"
                : "border-text-3 hover:border-text-1",
            )}
          />
        </Tip>
      }
      primary={
        <>
          <span className="text-text-1">{todo.title}</span>
          {todo.amount ? <span className="ml-2 text-text-2">{todo.amount.display}</span> : null}
        </>
      }
      secondary={rowParty(todo) || undefined}
      trail={<ModeMarks modes={marksOf(modes, "todo")} />}
      time={
        <span
          data-testid="now-due"
          title={whenLabel}
          className={cn("whitespace-nowrap", URGENCY_CLASS[urgency])}
        >
          {dueText}
        </span>
      }
      verbsKeepPlace
      verbs={
        <RowVerb
          keys={shownShortcut("now.done")}
          label="tick off"
          ariaLabel={withKey("Tick off", "now.done")}
          testId="now-done"
          onClick={() => state.onDone(item, "pointer")}
        />
      }
    />
  );
});

const sourceName = (line: UpdateLine) => displaySourceName(splitSourceName(line).name);

export const UpdatesRow = memo(function UpdatesRow({
  item,
  onLetGo,
  ...state
}: RowState & { item: Card; onLetGo: () => void }) {
  useKeymapVersion();
  const card = item.card;
  const lines = card.lines ?? [];
  const lookLines = lines.filter((line) => line.section === "needs_a_look");
  const otherLines = lines.filter((line) => line.section !== "needs_a_look");
  const needsLook = lookLines.length;
  const first = needsLook > 0 ? lookLines[0] : lines[0];
  const firstName = first ? sourceName(first) : undefined;
  const lookOthers =
    needsLook > 1
      ? [...new Set(lookLines.slice(1).map(sourceName))].filter((name) => name !== firstName)
      : [];
  const otherSources =
    needsLook > 0
      ? [...new Set(otherLines.map(sourceName))].filter(
          (name) => name !== firstName && !lookOthers.includes(name),
        )
      : [...new Set(lines.slice(1).map(sourceName))].filter((name) => name !== firstName);
  const headlineCountsLook = /\bneeds?\s+a\s+look\b/i.test(card.headline || card.line);
  return (
    <NowRow
      item={item}
      state={state}
      prefix="Open Notices"
      lead={<Bell aria-hidden className="size-4 shrink-0 text-text-3" strokeWidth={1.75} />}
      primary={<span data-testid="now-updates-line">{card.headline || card.line}</span>}
      secondary={
        lines.length > 0 ? (
          <span className="block whitespace-normal">
            {needsLook > 0 ? (
              <span data-testid="now-updates-look" className="text-cue">
                {headlineCountsLook
                  ? "Needs a look: "
                  : `${needsLook} need${needsLook === 1 ? "s" : ""} a look: `}
              </span>
            ) : null}
            {first ? (
              <span data-testid="now-updates-item">
                <span className="text-text-1">{sourceName(first)}</span>: {first.fact}
              </span>
            ) : null}
            {lookOthers.length > 0 ? (
              <span className="text-text-1">
                {" · "}
                {lookOthers.join(", ")}
              </span>
            ) : null}
            {needsLook > 0 ? (
              otherSources.length > 0 || card.more_line ? (
                <span data-testid="now-updates-others">
                  {" · Also in Notices: "}
                  {otherSources.length > 0 ? (
                    <span className="text-text-1">{otherSources.join(", ")}</span>
                  ) : null}
                  {otherSources.length > 0 && card.more_line
                    ? ` (${card.more_line})`
                    : card.more_line}
                </span>
              ) : null
            ) : (
              <>
                {otherSources.length > 0 ? (
                  <span data-testid="now-updates-others" className="text-text-1">
                    {" · "}
                    {otherSources.join(", ")}
                  </span>
                ) : null}
                {card.more_line ? ` · ${card.more_line}` : null}
              </>
            )}
          </span>
        ) : (
          card.more_line || undefined
        )
      }
      time={
        <span className="whitespace-nowrap">
          {card.cut_label
            ? inReaderClock(card.cut_label, [{ text: card.cut_label, at: card.since }])
            : sinceLabel(card.since)}
        </span>
      }
      verbs={
        <>
          <RowVerb
            keys={shownShortcut("nav.updates")}
            label="open"
            ariaLabel={withKey("Open Notices", "nav.updates")}
            testId="now-open-updates"
            onClick={() => state.onOpen(item)}
          />
          <RowVerb
            keys={shownShortcut("now.let-go-digest")}
            label="let go"
            short="let go"
            ariaLabel={withKey("Let go of this digest", "now.let-go-digest")}
            testId="now-let-go"
            onClick={onLetGo}
          />
        </>
      }
    />
  );
});

export const ReadingRow = memo(function ReadingRow({
  item,
  modes,
  ...state
}: RowState & { item: Pick; modes?: ThreadModes }) {
  useKeymapVersion();
  const pick = item.pick;
  const from = pick.sender_name?.trim() || pick.sender_email;
  return (
    <NowRow
      item={item}
      state={state}
      prefix="Open in Newsletters"
      detail={pick.why}
      lead={<Newspaper aria-hidden className="size-4 shrink-0 text-text-3" strokeWidth={1.75} />}
      primary={pick.subject}
      secondary={from}
      trail={<ModeMarks modes={marksOf(modes, "reading")} />}
      verbsKeepPlace
      verbs={
        <RowVerb
          keys={shownShortcut("now.done")}
          label="let go"
          short="let go"
          ariaLabel={withKey("Let go", "now.done")}
          testId="now-done"
          onClick={() => state.onDone(item, "pointer")}
        />
      }
    />
  );
});
