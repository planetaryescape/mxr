import { useQuery } from "@tanstack/react-query";
import { MoreHorizontal } from "lucide-react";
import { memo, useEffect, useMemo, useRef, useState, type ReactNode } from "react";

import { ModeMarks } from "@/components/ModeMark";
import { ModelMark } from "@/components/ModelMark";
import { SourceFiled } from "@/components/SourceFiled";
import { Received, When } from "@/components/When";
import { Row, RowVerb, type LampVia } from "@/components/Row";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Tip } from "@/components/Tip";
import { openMovePicker } from "@/features/arrivals/moves";
import { updateMoveSubject } from "@/features/arrivals/moveSubjects";
import { useRowGist, type RowGist } from "@/features/gists/rowGists";
import { fetchThread } from "@/features/mailbox/api";
import { otherModes, type ThreadModes } from "@/features/modes/membership";
import { useMarkRowSeen } from "@/features/modes/rowSeen";
import { formatLongDate, initials, plural } from "@/lib/format";
import { inReaderClock } from "@/lib/readerClock";
import { safeWebUrl } from "@/lib/safeUrl";
import { cn } from "@/lib/utils";
import { shownShortcut, withKey } from "@/lib/actions/definition";

import type { UpdateLine } from "./api";
import {
  canLetGoSource,
  canPinSource,
  canSweepSource,
  canTune,
  gistThread,
  openableLink,
  displaySourceName,
  splitSourceName,
  trackerStatus,
  trackLabel,
  trackReplacesFact,
  trailingItem,
  type SuggestedSetting,
  type TrailingItem,
} from "./digestView";
import { previewLines, previewSource } from "./emailPreview";
import { copyCode, lineSender } from "./copyCode";
import { useUpdatesHidden } from "./updatesVerbs";
import { useKeymapVersion } from "@/state/keymapStore";

/**
 * Clicks on these belong to the control or the peek inside the row, not to
 * the row body, so they never toggle the peek. Menus render in a portal but
 * their events still bubble to the row in React, hence the menu selector.
 */
/** A fact this long may not fit on the row's one line. */
const LONG_FACT = 70;

const PHONE_HIDDEN = "hidden sm:inline-flex";

const NOT_ROW_BODY = "button, a, [role='menu'], [role='region'], [role='status']";

export const UpdateLineRow = memo(function UpdateLineRow({
  line,
  index,
  lit,
  via,
  peeked,
  modes,
  onSelect,
  onLetGo,
  onNeedsMe,
  onTune,
  onOpenEmail,
  onTuneTo,
  onSweep,
  onPin,
  onTogglePeek,
  hint,
}: {
  line: UpdateLine;
  index: number;
  lit: boolean;
  via: LampVia;
  peeked: boolean;
  modes?: ThreadModes;
  onSelect: (line: UpdateLine) => void;
  onLetGo: (line: UpdateLine) => void;
  onNeedsMe: (line: UpdateLine) => void;
  onTune: (line: UpdateLine) => void;
  onOpenEmail: (line: UpdateLine) => void;
  onTuneTo: (line: UpdateLine, setting: SuggestedSetting) => void;
  onSweep: (line: UpdateLine) => void;
  onPin: (line: UpdateLine) => void;
  onTogglePeek: (line: UpdateLine) => void;
  hint?: ReactNode;
}) {
  useKeymapVersion();
  const leaving = useUpdatesHidden((s) => s.leaving.has(line.id));
  const markRowSeen = useMarkRowSeen("updates");
  const openedRow = useRef<string | undefined>(undefined);
  useEffect(() => {
    if (!peeked) {
      openedRow.current = undefined;
    } else if (openedRow.current !== line.id) {
      openedRow.current = line.id;
      markRowSeen(line);
    }
  }, [peeked, line, markRowSeen]);
  const hide = useUpdatesHidden((s) => s.hide);
  const [menuOpen, setMenuOpen] = useState(false);
  const rowRef = useRef<HTMLLIElement>(null);
  const returnFocus = useRef(true);
  const toDialog = (action: () => void) => () => {
    returnFocus.current = false;
    action();
  };
  const pinned = line.latest_message_pinned ?? false;
  const rawLink = openableLink(line);
  const link =
    rawLink && safeWebUrl(rawLink.url) ? { ...rawLink, url: safeWebUrl(rawLink.url)! } : null;
  const { name: rawName, host } = splitSourceName(line);
  const name = displaySourceName(rawName);
  const parcel = line.tracker?.kind === "parcel";
  const delivered = parcel && line.tracker?.state === "delivered";
  const track = parcel ? trackLabel(line) : null;
  const trackStands = trackReplacesFact(line, track);
  const gistThreadId = gistThread(line);
  const stored = useRowGist(gistThreadId ?? "");
  const gist =
    stored && stored.newest !== null && stored.newest === line.latest_message_id
      ? stored
      : undefined;
  const trailing = trailingItem(line, gist?.about ?? line.fact);
  const note =
    trailing && trailing.kind !== "todo_suggestion" && trailing.kind !== "in_todo"
      ? trailing.text
      : null;
  const canToDo = !line.in_todo && Boolean(line.todo_suggestion || line.latest_message_id);
  const fact = trackStands ? track : (gist?.about ?? line.fact);
  const landIds = useMemo(
    () => [...(line.thread_ids ?? []), ...(line.message_ids ?? []).slice(-20)],
    [line.thread_ids, line.message_ids],
  );

  return (
    <Row
      accountId={line.account_id}
      ref={rowRef}
      data-index={index}
      data-testid="update-line"
      data-line-id={line.id}
      data-section={line.section}
      data-source={line.source_key}
      data-focused={lit ? "true" : undefined}
      lit={lit}
      via={via}
      unread={line.unread ?? undefined}
      unreadLabel="Unseen"
      leaving={leaving}
      land={landIds}
      tabIndex={lit ? 0 : -1}
      onClick={(event) => {
        const target = event.target;
        if (target instanceof Element && target.closest(NOT_ROW_BODY)) return;
        onSelect(line);
        onTogglePeek(line);
      }}
      onFocusCapture={() => onSelect(line)}
      onAnimationEnd={leaving ? () => hide([line.id]) : undefined}
      lead={<SourceMark name={name} />}
      wrap="phone"
      verbsKeepPlace
      primary={
        <span
          className={
            note ? "max-sm:flex max-sm:flex-wrap max-sm:items-baseline max-sm:gap-x-2" : undefined
          }
        >
          <span
            data-testid="update-source"
            title={line.source_name}
            className={note ? "max-sm:max-w-full max-sm:shrink-0 max-sm:truncate" : undefined}
          >
            {name}
            {host ? (
              <span data-testid="update-host" className="type-meta ml-1 text-text-3 max-sm:hidden">
                {` (${host})`}
              </span>
            ) : null}
          </span>
          {line.code ? (
            <Tip label={withKey("Copy the code", "updates.copy-code")}>
              <button
                type="button"
                data-testid="update-code"
                aria-label={`Copy code ${line.code}`}
                className="type-meta ml-3 rounded border border-border px-1.5 tabular-nums tracking-wider text-text-1 hover:bg-muted"
                onClick={(event) => {
                  event.stopPropagation();
                  if (line.code) copyCode(line.code, lineSender(name, line.sender_email));
                }}
              >
                {line.code}
              </button>
            </Tip>
          ) : null}
          {note ? (
            <span className="type-meta min-w-0 truncate text-text-3 sm:hidden">{note}</span>
          ) : null}
        </span>
      }
      secondary={
        <>
          <span
            data-testid="update-fact"
            data-gist={gist ? "true" : undefined}
            title={line.fact}
            className={delivered ? "text-text-2" : "text-text-1"}
          >
            {fact}
            {track && !trackStands ? (
              <span className="type-meta ml-2 text-text-3">{track}</span>
            ) : null}
          </span>
          {line.source_filed_at ? (
            <span className="type-meta ml-2 text-text-3 max-sm:hidden">
              <SourceFiled value={line.source_filed_at} />
            </span>
          ) : null}
        </>
      }
      trail={
        trailing || otherModes(modes, "updates").length > 0 ? (
          <span className="inline-flex items-center gap-2">
            <ModeMarks modes={otherModes(modes, "updates")} />
            {trailing ? (
              <span className="max-sm:hidden">
                <TrailingValue
                  item={trailing}
                  todoTitle={line.todo_title}
                  onNeedsMe={() => onNeedsMe(line)}
                />
              </span>
            ) : null}
          </span>
        ) : null
      }
      time={
        <time dateTime={line.latest_at} title={formatLongDate(line.latest_at)}>
          <When value={line.latest_at} />
        </time>
      }
      verbs={
        <>
          <RowVerb
            keys={shownShortcut("updates.peek")}
            label="peek"
            className={PHONE_HIDDEN}
            onClick={() => onTogglePeek(line)}
          />
          {canLetGoSource(line) ? (
            <RowVerb
              keys={shownShortcut("updates.let-go-source")}
              label="let go"
              className={PHONE_HIDDEN}
              onClick={() => onLetGo(line)}
            />
          ) : null}
          {canToDo ? (
            <RowVerb
              keys={shownShortcut("updates.needs-me")}
              label="to-do"
              className={PHONE_HIDDEN}
              ariaLabel={
                line.todo_suggestion ? `Add to Todos: ${line.todo_title}` : "This needs me: to-do"
              }
              onClick={() => onNeedsMe(line)}
            />
          ) : null}
          {line.code ? (
            <RowVerb
              keys={shownShortcut("updates.copy-code")}
              label="copy code"
              onClick={() => line.code && copyCode(line.code, lineSender(name, line.sender_email))}
            />
          ) : null}
          {line.latest_thread_id ? (
            <RowVerb
              keys={shownShortcut("updates.open-email")}
              label="email"
              className={PHONE_HIDDEN}
              onClick={() => onOpenEmail(line)}
            />
          ) : null}
          <DropdownMenu open={menuOpen} onOpenChange={setMenuOpen}>
            <DropdownMenuTrigger asChild>
              <Button
                variant="ghost"
                size="icon-xs"
                className="pointer-coarse:size-11"
                aria-label={`More actions for ${name}`}
                data-testid="update-more"
                onClick={(event) => event.stopPropagation()}
              >
                <MoreHorizontal aria-hidden />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent
              align="end"
              className="min-w-44"
              onCloseAutoFocus={(event) => {
                // Radix would focus the More trigger; the row is where the keys are.
                event.preventDefault();
                if (returnFocus.current) rowRef.current?.focus();
                returnFocus.current = true;
              }}
            >
              {canToDo ? (
                <DropdownMenuItem onSelect={() => onNeedsMe(line)}>
                  {line.todo_suggestion ? "Add to Todos" : "This needs me"}
                </DropdownMenuItem>
              ) : null}
              {link ? (
                <DropdownMenuItem asChild>
                  <a href={link.url} target="_blank" rel="noreferrer noopener">
                    Open {link.domain}
                  </a>
                </DropdownMenuItem>
              ) : null}
              {line.latest_thread_id ? (
                <DropdownMenuItem onSelect={toDialog(() => onOpenEmail(line))}>
                  Open email
                </DropdownMenuItem>
              ) : null}
              {canPinSource(line) ? (
                <DropdownMenuItem onSelect={() => onPin(line)}>
                  {pinned ? "Unpin" : "Pin"}
                </DropdownMenuItem>
              ) : null}
              {canSweepSource(line) ? (
                <DropdownMenuItem onSelect={toDialog(() => onSweep(line))}>
                  Sweep sender
                </DropdownMenuItem>
              ) : null}
              {canLetGoSource(line) ? (
                <DropdownMenuItem onSelect={toDialog(() => onLetGo(line))}>Let go</DropdownMenuItem>
              ) : null}
              {updateMoveSubject(line) ? (
                <>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem
                    onSelect={toDialog(() => {
                      const subject = updateMoveSubject(line);
                      if (subject) openMovePicker(subject, false);
                    })}
                  >
                    Move email to mode…
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    onSelect={toDialog(() => {
                      const subject = updateMoveSubject(line);
                      if (subject) openMovePicker(subject, true);
                    })}
                  >
                    Move sender to mode…
                  </DropdownMenuItem>
                </>
              ) : null}
              {canTune(line) ? (
                <DropdownMenuItem onSelect={toDialog(() => onTune(line))}>Tune…</DropdownMenuItem>
              ) : null}
              {line.suggestion ? (
                <>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem onSelect={() => onTuneTo(line, "muted")}>Mute</DropdownMenuItem>
                  <DropdownMenuItem onSelect={() => onTuneTo(line, "changes_only")}>
                    Changes only
                  </DropdownMenuItem>
                </>
              ) : null}
            </DropdownMenuContent>
          </DropdownMenu>
        </>
      }
      hint={
        <>
          {line.source_filed_at ? (
            <div className="ml-10 mb-1 sm:hidden">
              <SourceFiled value={line.source_filed_at} />
            </div>
          ) : null}
          {peeked ? (
            <Peek
              line={line}
              gist={gist}
              showFact={trackStands || (!gist && line.fact.length > LONG_FACT)}
              onOpenEmail={onOpenEmail}
              onTuneTo={onTuneTo}
            />
          ) : null}
          {hint}
        </>
      }
    />
  );
});

function SourceMark({ name }: { name: string }) {
  return (
    <span
      aria-hidden
      className="type-meta grid size-7 shrink-0 place-items-center rounded-md bg-muted text-text-2"
    >
      {initials(name)}
    </span>
  );
}

function TrailingValue({
  item,
  todoTitle,
  onNeedsMe,
}: {
  item: TrailingItem;
  todoTitle: string;
  onNeedsMe: () => void;
}) {
  switch (item.kind) {
    case "in_todo":
      return <span data-testid="update-in-todo">{item.text}</span>;
    case "todo_suggestion":
      return (
        <Button
          data-testid="update-todo-suggestion"
          size="xs"
          variant="ghost"
          tabIndex={-1}
          aria-label={`Add to Todos: ${todoTitle}`}
          onClick={(event) => {
            event.stopPropagation();
            onNeedsMe();
          }}
          className={cn(PHONE_HIDDEN, "text-text-2 hover:text-text-1 pointer-coarse:h-11")}
        >
          Add to Todos?
        </Button>
      );
    case "delta":
      return (
        <span data-testid="update-delta" title={item.title} className="whitespace-nowrap">
          {item.text}
        </span>
      );
    case "amount":
      return (
        <span data-testid="update-amount" className="whitespace-nowrap">
          {item.text}
        </span>
      );
    case "count":
      return (
        <span data-testid="update-count" className="whitespace-nowrap">
          {item.text}
        </span>
      );
  }
}

function Peek({
  line,
  gist,
  showFact,
  onOpenEmail,
  onTuneTo,
}: {
  line: UpdateLine;
  gist: RowGist | undefined;
  showFact: boolean;
  onOpenEmail: (line: UpdateLine) => void;
  onTuneTo: (line: UpdateLine, setting: SuggestedSetting) => void;
}) {
  const { name } = splitSourceName(line);
  const rawLink = openableLink(line);
  const link =
    rawLink && safeWebUrl(rawLink.url) ? { ...rawLink, url: safeWebUrl(rawLink.url)! } : null;
  const tracker = line.tracker;
  const parcelItems = (tracker?.items ?? []).filter((item) => item.name.trim());
  const trackingNumber = tracker?.tracking_number?.trim() || undefined;
  const orderNumber = tracker?.order_number?.trim() || undefined;
  const status = [
    trackerStatus(line),
    tracker?.detail ? inReaderClock(tracker.detail, line.clock_times) : null,
  ]
    .filter(Boolean)
    .join(" · ");
  const numbers = line.numbers ?? [];
  return (
    <div
      role="region"
      aria-label={`Details for ${name}`}
      data-testid="update-peek"
      className="type-body mx-5 mb-2 ml-16 mt-1 min-w-0 space-y-2 break-words border-l border-rule pl-3 text-text-2"
    >
      {/* The row truncates the fact to one line, so a long one is whole here. */}
      {showFact ? <p data-testid="update-fact-full">{line.fact}</p> : null}
      {gist ? (
        <>
          <p data-testid="update-subject">Subject: {line.fact}</p>
          {gist.ask ? (
            <p data-testid="update-gist-ask">
              <span className="font-medium text-text-1">Asks:</span> {gist.ask}
            </p>
          ) : null}
        </>
      ) : null}
      <EmailPreview line={line} />
      <p data-testid="update-why">{inReaderClock(line.why, line.clock_times)}</p>
      {line.auto_todo ? <p data-testid="update-auto-todo">{line.auto_todo.reason_text}</p> : null}
      {numbers.length > 0 ? (
        <p data-testid="update-numbers">
          Numbers: {numbers.map((number) => number.raw).join(", ")}
        </p>
      ) : null}
      {status ? <p>{status}</p> : null}
      {/* Repeats of one alert fold into the line; the row shows the latest, the peek says how many. */}
      {!tracker && line.count > 1 ? (
        <p data-testid="update-count-folded">{plural(line.count, "email")} in this digest</p>
      ) : null}
      {parcelItems.length > 0 ? (
        <ul aria-label="Available parcel items" className="list-inside list-disc">
          {parcelItems.map((item, itemIndex) => (
            // oxlint-disable-next-line react/no-array-index-key
            <li key={`${itemIndex}:${item.name}:${item.quantity ?? ""}`}>
              {item.name}
              {item.quantity !== undefined ? ` · quantity ${item.quantity}` : ""}
            </li>
          ))}
        </ul>
      ) : null}
      {trackingNumber || orderNumber ? (
        <p data-testid="parcel-identity">
          {trackingNumber ? `Tracking reference: ${trackingNumber}` : null}
          {trackingNumber && orderNumber ? " · " : null}
          {orderNumber ? `Order reference: ${orderNumber}` : null}
        </p>
      ) : null}
      {line.time_label ? <p>At {inReaderClock(line.time_label, line.clock_times)}</p> : null}
      {gist ? (
        <p data-testid="update-gist-source">
          <EmailSource gist={gist} />
        </p>
      ) : null}
      {line.suggestion ? (
        <div data-testid="update-suggestion" className="space-y-1.5">
          <p className="text-text-1">{line.suggestion}</p>
          <div className="flex flex-wrap gap-1.5">
            <Button size="sm" variant="outline" onClick={() => onTuneTo(line, "muted")}>
              Mute
            </Button>
            <Button size="sm" variant="ghost" onClick={() => onTuneTo(line, "changes_only")}>
              Changes only
            </Button>
          </div>
        </div>
      ) : null}
      {link || line.latest_thread_id ? (
        <div className="flex flex-wrap gap-1.5 pt-0.5">
          {link ? (
            <Button asChild size="sm" variant="ghost">
              <a
                href={link.url}
                target="_blank"
                rel="noreferrer noopener"
                title={`Opens ${link.domain}`}
              >
                Open {link.domain}
              </a>
            </Button>
          ) : null}
          {line.latest_thread_id ? (
            <Button size="sm" variant="ghost" onClick={() => onOpenEmail(line)}>
              Open email
            </Button>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

function EmailSource({ gist }: { gist: RowGist }) {
  const provenance = gist.provenance;
  if (!provenance) return <span className="type-meta text-text-3">{gist.source}</span>;
  const cloud = provenance.locality === "cloud";
  return (
    <>
      <ModelMark model={provenance.model} leavesMachine={cloud} />
      <span className="type-meta text-text-3">
        {" "}
        · {cloud ? "from this email only" : "from this email"}
      </span>
    </>
  );
}

function EmailPreview({ line }: { line: UpdateLine }) {
  const threadId = line.latest_thread_id;
  const thread = useQuery({
    queryKey: ["thread", threadId],
    queryFn: () => fetchThread(threadId ?? ""),
    enabled: Boolean(threadId),
    staleTime: 60_000,
    retry: false,
  });
  const body = thread.data?.bodies?.find(
    (candidate) => candidate.message_id === line.latest_message_id,
  );
  const lines = previewLines(previewSource(body));
  return (
    <>
      <p data-testid="update-arrived" className="type-meta text-text-2">
        <Received value={line.latest_at} />
      </p>
      {lines.length > 0 ? (
        <p
          data-testid="update-preview"
          className="type-reading max-w-[68ch] whitespace-pre-line text-text-1"
        >
          {lines.join("\n")}
        </p>
      ) : null}
    </>
  );
}
