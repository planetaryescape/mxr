import { useQuery } from "@tanstack/react-query";
import { Check, Info, Mail, RotateCcw } from "lucide-react";
import { memo, useEffect, useRef, useState, type ReactNode } from "react";

import { ModeMarks } from "@/components/ModeMark";
import { Row, RowVerb, type LampVia } from "@/components/Row";
import { Received, useReceived } from "@/components/When";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { fetchThread } from "@/features/mailbox/api";
import { otherModes, type ThreadModes } from "@/features/modes/membership";
import { useMarkRowSeen } from "@/features/modes/rowSeen";
import { formatLongDate } from "@/lib/format";
import { useClockLabel } from "@/lib/minuteClock";
import { shownShortcut, withKey } from "@/lib/actions/definition";
import { cn } from "@/lib/utils";

import type { Todo, TodoField } from "./api";
import { MicrosoftTodoAction } from "./MicrosoftTodoAction";
import { resolveSuggestion, useTodoHidden } from "./todoVerbs";
import {
  dueByToday,
  fieldLabel,
  linkLine,
  orderedFields,
  provenanceSummary,
  rowSecondary,
  type Band,
} from "./todoRows";
import { useKeymapVersion } from "@/state/keymapStore";

function Details({
  todo,
  onOpenEmail,
  onOpenResolution,
}: {
  todo: Todo;
  onOpenEmail: () => void;
  onOpenResolution: (todo: Todo, threadId: string, messageId: string) => void;
}) {
  const arrived = useReceived(todo.source_date);
  const filed = useReceived(todo.source_filed_at);
  const thread = useQuery({
    queryKey: ["thread", todo.thread_id ?? ""],
    queryFn: () => fetchThread(todo.thread_id ?? ""),
    enabled: Boolean(todo.thread_id),
    staleTime: 60_000,
  });
  const message =
    thread.data?.messages.find((entry) => entry.id === todo.source_message_id) ??
    thread.data?.messages.at(-1);
  const gate = linkLine(todo);
  const paymentDetails =
    todo.fields.find((field) => field.field === "payment_details")?.evidence ?? null;
  const seenEvidence = new Set([todo.why]);
  const fields = orderedFields(todo.fields).map((field) => {
    const evidence = field.evidence && !seenEvidence.has(field.evidence) ? field.evidence : null;
    if (evidence) seenEvidence.add(evidence);
    return { field, evidence };
  });
  const sources = fields.filter(({ field }) => !field.field.startsWith("asks_"));
  const diagnostics = fields.filter(({ field }) => field.field.startsWith("asks_"));
  return (
    <div
      data-testid="todo-source"
      className="type-body mx-5 mb-2 mt-1 grid grid-cols-[minmax(0,1fr)] gap-2 border-l border-rule pl-3 text-text-2 [overflow-wrap:anywhere]"
    >
      <dl className="grid grid-cols-[6.5rem_minmax(0,1fr)] gap-x-3 gap-y-0.5">
        {todo.source_date ? (
          <FieldLine label="Arrived">
            <time
              dateTime={todo.source_date}
              title={`Arrived ${formatLongDate(todo.source_date)}`}
              data-testid="todo-arrived"
            >
              {arrived}
            </time>
          </FieldLine>
        ) : null}
        {todo.source_filed_at ? (
          <FieldLine label="Filed">
            <time
              dateTime={todo.source_filed_at}
              title={`Left the inbox ${formatLongDate(todo.source_filed_at)}`}
              data-testid="todo-filed"
            >
              {filed}
            </time>
            <span className="text-text-3">
              {" "}
              The email left your inbox; this to-do is still open.
            </span>
          </FieldLine>
        ) : null}
        <FieldLine label="Why">
          <span data-testid="todo-why">{todo.why}</span>
        </FieldLine>
        {paymentDetails ? (
          <FieldLine label="Payment">
            <span data-testid="todo-payment-details">{paymentDetails}</span>
          </FieldLine>
        ) : null}
        {todo.next ? <FieldLine label="Next">{todo.next}</FieldLine> : null}
      </dl>
      {gate ? <p>{gate}</p> : null}
      {todo.resolution ? <Resolution todo={todo} onOpenResolution={onOpenResolution} /> : null}
      <MicrosoftTodoAction key={todo.id} todo={todo} />
      <div>
        {thread.isLoading ? (
          <p>Loading the email…</p>
        ) : message ? (
          <>
            <p className="truncate">
              <span className="text-text-1">{message.sender}</span>
              {", "}
              <time dateTime={message.date} title={formatLongDate(message.date)}>
                <Received value={message.date} />
              </time>
              {" · "}
              {message.subject || "(no subject)"}
            </p>
            <p className="line-clamp-3">{message.snippet}</p>
          </>
        ) : null}
        {todo.thread_id ? (
          <Button type="button" variant="ghost" size="sm" onClick={onOpenEmail} className="mt-1">
            Open the email
          </Button>
        ) : null}
      </div>
      <FieldSources label="Field sources" fields={sources} />
      <FieldSources label="Diagnostics" fields={diagnostics} />
    </div>
  );
}

function FieldSources({
  label,
  fields,
}: {
  label: string;
  fields: readonly { field: TodoField; evidence: string | null }[];
}) {
  if (fields.length === 0) return null;
  return (
    <details onClick={(event) => event.stopPropagation()}>
      <summary className="cursor-pointer text-text-2">{label}</summary>
      <dl className="mt-2 grid grid-cols-[6.5rem_minmax(0,1fr)] gap-x-3 gap-y-0.5">
        {fields.map(({ field, evidence }) => (
          <FieldLine key={field.field} label={fieldLabel(field.field)}>
            <span className="text-text-1">{field.source_label}</span>
            {evidence ? <span>: &ldquo;{evidence}&rdquo;</span> : null}
            {field.checked ? null : (
              <span data-testid="todo-field-unchecked" className="type-meta ml-2 text-text-3">
                unchecked
              </span>
            )}
          </FieldLine>
        ))}
      </dl>
    </details>
  );
}

function FieldLine({ label, children }: { label: string; children: ReactNode }) {
  return (
    <>
      <dt className="text-text-3">{label}</dt>
      <dd className="min-w-0">{children}</dd>
    </>
  );
}

function Resolution({
  todo,
  onOpenResolution,
}: {
  todo: Todo;
  onOpenResolution: (todo: Todo, threadId: string, messageId: string) => void;
}) {
  const [preview, setPreview] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const requestInFlight = useRef(false);
  const resolution = todo.resolution;
  const identity = `${todo.id}\u0000${resolution?.id ?? ""}\u0000${resolution?.status ?? ""}`;
  const currentIdentity = useRef(identity);
  const mounted = useRef(false);
  currentIdentity.current = identity;
  useEffect(() => {
    setPreview(null);
  }, [identity]);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const run = async (action: "preview" | "accept" | "dismiss" | "undo") => {
    if (!resolution || requestInFlight.current) return;
    requestInFlight.current = true;
    setBusy(true);
    const requested = identity;
    try {
      const result = await resolveSuggestion(todo, action);
      if (
        action === "preview" &&
        result &&
        mounted.current &&
        currentIdentity.current === requested
      ) {
        setPreview(result.summary);
      }
    } finally {
      requestInFlight.current = false;
      if (mounted.current) setBusy(false);
    }
  };

  if (resolution?.status === "pending") {
    return (
      <div data-testid="todo-resolution" className="grid gap-2">
        <p className={cn("text-text-1", preview ? "" : "line-clamp-2")}>
          Later email: &ldquo;{resolution.quote}&rdquo;
        </p>
        {preview ? <p data-testid="todo-resolution-preview">{preview}</p> : null}
        <div className="flex flex-wrap items-center gap-2">
          <Button
            type="button"
            variant="ghost"
            size="sm"
            onClick={() => onOpenResolution(todo, resolution.thread_id, resolution.message_id)}
          >
            Source email
          </Button>
          {!preview ? (
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={busy}
              onClick={() => void run("preview")}
            >
              {busy ? "Reviewing…" : "Review"}
            </Button>
          ) : (
            <>
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={busy}
                onClick={() => void run("accept")}
              >
                {resolution.action === "complete" ? "Accept and complete" : "Accept new date"}
              </Button>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={busy}
                onClick={() => void run("dismiss")}
              >
                Dismiss offer
              </Button>
            </>
          )}
        </div>
      </div>
    );
  }
  if (resolution?.status === "accepted") {
    return (
      <p>
        Applied from &ldquo;{resolution.quote}&rdquo;.{" "}
        <Button
          type="button"
          variant="ghost"
          size="sm"
          disabled={busy}
          onClick={() => void run("undo")}
        >
          Undo
        </Button>
      </p>
    );
  }
  return null;
}

export interface TodoRowProps {
  todo: Todo;
  band: Band;
  index: number;
  lit: boolean;
  via: LampVia;
  details: boolean;
  modes?: ThreadModes;
  onSelect: (todo: Todo) => void;
  onDone: (todo: Todo, via: LampVia) => void;
  onRestore: (todo: Todo) => void;
  onOpenEmail: (todo: Todo) => void;
  onToggleDetails: (todo: Todo) => void;
  onOpenResolution: (todo: Todo, threadId: string, messageId: string) => void;
  hint?: ReactNode;
}

function actBy(whenLabel: string): string {
  const parts = whenLabel.split(" · ");
  return parts.find((part) => part.startsWith("act by")) ?? parts.at(-1) ?? whenLabel;
}

export const TodoRow = memo(function TodoRow({
  todo,
  band,
  index,
  lit,
  via,
  details,
  modes,
  onSelect,
  onDone,
  onRestore,
  onOpenEmail,
  onToggleDetails,
  onOpenResolution,
  hint,
}: TodoRowProps) {
  useKeymapVersion();
  const markRowSeen = useMarkRowSeen("todo");
  const openedRow = useRef<string | undefined>(undefined);
  useEffect(() => {
    if (!details) {
      openedRow.current = undefined;
    } else if (openedRow.current !== todo.id) {
      openedRow.current = todo.id;
      markRowSeen(todo);
    }
  }, [details, todo, markRowSeen]);
  const leaving = useTodoHidden((s) => s.leaving.has(todo.id));
  const hide = useTodoHidden((s) => s.hide);
  const clock = useClockLabel(
    (now) => `${dueByToday(todo, now) ? "1" : "0"}${rowSecondary(todo, now) ?? ""}`,
  );
  const cue = clock.startsWith("1");
  const secondary = clock.slice(1);
  const done = band === "done";
  const { unchecked } = provenanceSummary(todo.fields);
  const askQuote = todo.fields.find((field) => field.field === "quote")?.evidence;
  return (
    <Row
      accountId={todo.account_id}
      data-index={index}
      data-testid="todo-row"
      data-id={todo.id}
      data-band={band}
      data-overdue={todo.overdue ? "true" : undefined}
      data-focused={lit ? "true" : undefined}
      aria-current={lit ? "true" : undefined}
      lit={lit}
      via={via}
      unread={todo.unread ?? undefined}
      unreadLabel="Unseen"
      leaving={leaving}
      land={[todo.thread_id, todo.source_message_id]}
      onClick={() => onSelect(todo)}
      onAnimationEnd={leaving ? () => hide([todo.id]) : undefined}
      leadControl
      lead={
        <Checkbox
          checked={done}
          data-testid="todo-done"
          aria-label={done ? `Reopen ${todo.title}` : `Tick off ${todo.title}`}
          title={done ? "Reopen" : withKey("Tick off", "todo.done")}
          onClick={(event) => event.stopPropagation()}
          onCheckedChange={(checked) => (checked ? onDone(todo, "pointer") : onRestore(todo))}
          className={cn(
            "size-4 bg-transparent shadow-none",
            todo.overdue && !done
              ? "border-danger/70 hover:border-danger"
              : "border-text-3 hover:border-text-1",
          )}
        />
      }
      primary={
        <>
          <span data-testid="todo-title" className={cn(done && "text-text-3 line-through")}>
            {todo.title}
          </span>
          {todo.amount ? (
            <span data-testid="todo-amount" className="type-meta ml-2 text-text-2">
              {todo.amount.display}
            </span>
          ) : null}
        </>
      }
      secondary={
        <span data-testid="todo-secondary" className="flex min-w-0 items-baseline gap-2">
          <span data-testid="todo-request-and-quote" className="min-w-0 flex-1 truncate">
            {secondary}
            {askQuote ? (
              <>
                {secondary ? " · " : null}
                <span data-testid="todo-ask-quote" className="text-text-2" title={askQuote}>
                  &ldquo;{askQuote}&rdquo;
                </span>
              </>
            ) : null}
          </span>
          {/* Keep the phone's window visible beside the single evidence line. */}
          <span
            data-testid="todo-mobile-when"
            title={todo.when_label}
            className={cn(
              "shrink-0 sm:hidden",
              !done && (todo.overdue ? "text-danger" : cue && "text-cue"),
            )}
          >
            {actBy(todo.when_label)}
          </span>
        </span>
      }
      trail={
        <>
          <ModeMarks modes={otherModes(modes, "todo")} />
          {unchecked > 0 ? (
            <span
              data-testid="todo-unchecked"
              title={orderedFields(todo.fields)
                .filter((field) => !field.checked)
                .map((field) => `${fieldLabel(field.field)}: ${field.source_label}`)
                .join("\n")}
            >
              unchecked
            </span>
          ) : null}
        </>
      }
      time={
        <span
          data-testid="todo-when"
          title={todo.when_label}
          className={cn(
            "hidden max-w-[16rem] truncate sm:inline @3xl/list:max-w-[24rem]",
            !done && (todo.overdue ? "text-danger" : cue && "text-cue"),
          )}
        >
          {todo.when_label}
        </span>
      }
      verbs={
        done ? (
          <>
            <RowVerb
              keys={shownShortcut("todo.primary")}
              label="reopen"
              Icon={RotateCcw}
              onClick={() => onRestore(todo)}
            />
            <RowVerb label="details" Icon={Info} onClick={() => onToggleDetails(todo)} />
          </>
        ) : (
          <>
            <RowVerb
              keys={shownShortcut("todo.done")}
              label="done"
              Icon={Check}
              testId="todo-tick"
              ariaLabel={`Tick off ${todo.title}`}
              onClick={() => onDone(todo, "pointer")}
            />
            {todo.thread_id ? (
              <RowVerb
                keys={shownShortcut("todo.open-email")}
                label="email"
                Icon={Mail}
                onClick={() => onOpenEmail(todo)}
              />
            ) : null}
            <RowVerb label="details" Icon={Info} onClick={() => onToggleDetails(todo)} />
          </>
        )
      }
      hint={
        <>
          {details ? (
            <Details
              todo={todo}
              onOpenEmail={() => onOpenEmail(todo)}
              onOpenResolution={onOpenResolution}
            />
          ) : null}
          {hint}
        </>
      }
    />
  );
});
