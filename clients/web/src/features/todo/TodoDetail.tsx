import { useQuery } from "@tanstack/react-query";
import { Check, ChevronRight, Mail, PenLine, X } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";

import { KeyChip } from "@/components/KeyChip";
import { Received, useReceived } from "@/components/When";
import { Button } from "@/components/ui/button";
import { fetchThread } from "@/features/mailbox/api";
import type { AddressView } from "@/features/mailbox/types";
import { openMailDialog } from "@/features/mail-actions/mailDialogStore";
import { shownShortcut } from "@/lib/actions/definition";
import { formatLongDate } from "@/lib/format";
import { useClockLabel } from "@/lib/minuteClock";
import { cn } from "@/lib/utils";
import { useKeymapVersion } from "@/state/keymapStore";

import type { Todo, TodoField } from "./api";
import { MicrosoftTodoAction } from "./MicrosoftTodoAction";
import { PaymentDetails } from "./PaymentDetails";
import { whenLabel } from "./todoFacts";
import { fieldLabel, linkLine, orderedFields } from "./todoRows";
import {
  dueDate,
  dueFace,
  kindFace,
  mayHavePayment,
  snoozeChoices,
  URGENCY_CLASS,
} from "./todoFacts";
import { putOff, resolveSuggestion } from "./todoVerbs";

export interface TodoDetailProps {
  todo: Todo;
  done: boolean;
  inline?: boolean;
  onDone: (todo: Todo) => void;
  onRestore: (todo: Todo) => void;
  onOpenEmail: (todo: Todo) => void;
  onOpenResolution: (todo: Todo, threadId: string, messageId: string) => void;
}

const nameOf = (address: AddressView) => address.name?.trim() || address.email;

const people = (list: readonly AddressView[] | undefined) =>
  list && list.length > 0 ? list.map(nameOf).join(", ") : null;

export function TodoDetail({
  todo,
  done,
  inline = false,
  onDone,
  onRestore,
  onOpenEmail,
  onOpenResolution,
}: TodoDetailProps) {
  useKeymapVersion();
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
  const [urgency, dueText] = useClockLabel((now) => {
    const due = dueFace(todo, now);
    return `${due.urgency}|${due.text}`;
  }).split("|") as [keyof typeof URGENCY_CLASS, string];
  const { label: kindLabel, Icon: KindIcon } = kindFace(todo.kind);
  const quote = todo.fields.find((field) => field.field === "quote")?.evidence;
  const gate = linkLine(todo);
  const to = people(message?.to);
  const cc = people(message?.cc);
  const from = todo.counterparty ?? message?.sender ?? todo.person_label;
  return (
    <div
      data-testid={inline ? "todo-source" : "todo-detail"}
      className={cn(
        "grid grid-cols-[minmax(0,1fr)] content-start gap-6 [overflow-wrap:anywhere]",
        inline ? "mx-5 mb-4 mt-2" : "mx-auto w-full max-w-[42rem] px-8 pb-12 pt-7",
      )}
    >
      {inline ? null : (
        <header className="grid gap-2">
          <p className="type-meta flex items-center gap-1.5 text-text-2">
            <KindIcon aria-hidden className="size-3.5" />
            {kindLabel}
          </p>
          <h2 data-testid="todo-detail-title" className="type-title text-balance text-text-1">
            {todo.title}
          </h2>
          {todo.amount || dueText ? (
            <p className="type-heading flex flex-wrap items-baseline gap-x-2.5 tabular-nums">
              {todo.amount ? <span className="text-text-1">{todo.amount.display}</span> : null}
              {dueText && !done ? <span className={URGENCY_CLASS[urgency]}>{dueText}</span> : null}
            </p>
          ) : null}
        </header>
      )}

      <Actions
        todo={todo}
        done={done}
        onDone={onDone}
        onRestore={onRestore}
        onOpenEmail={onOpenEmail}
      />

      {todo.resolution ? <Resolution todo={todo} onOpenResolution={onOpenResolution} /> : null}
      {todo.looks_done && todo.resolution?.status !== "pending" ? (
        <p className="type-body text-text-1">Looks done: {todo.looks_done.reason}</p>
      ) : null}

      <dl className="type-body grid grid-cols-[5rem_minmax(0,1fr)] gap-x-3 gap-y-1.5">
        {from ? <Fact label="From">{from}</Fact> : null}
        {to ? <Fact label="To">{to}</Fact> : null}
        {cc ? <Fact label="Copied">{cc}</Fact> : null}
        {todo.source_date ? (
          <Fact label="Arrived">
            <time
              dateTime={todo.source_date}
              title={`Arrived ${formatLongDate(todo.source_date)}`}
              data-testid="todo-arrived"
            >
              {arrived}
            </time>
          </Fact>
        ) : null}
        {todo.source_filed_at ? (
          <Fact label="Archived">
            <time
              dateTime={todo.source_filed_at}
              title={`Left the inbox ${formatLongDate(todo.source_filed_at)}`}
              data-testid="todo-filed"
            >
              {filed}
            </time>
            <span className="text-text-2">. This to-do is still open.</span>
          </Fact>
        ) : null}
        <Fact label="Due">
          {todo.due_at ? (
            <time dateTime={todo.due_at}>{dueDate(todo.due_at)}</time>
          ) : (
            <span className="text-text-2">{whenLabel(todo) || "No date"}</span>
          )}
        </Fact>
        {quote && todo.why.includes(quote) ? null : (
          <Fact label="Why">
            <span data-testid="todo-why">{todo.why}</span>
          </Fact>
        )}
      </dl>

      {mayHavePayment(todo) ? <PaymentDetails key={todo.id} todo={todo} /> : null}

      {todo.thread_id ? (
        <section aria-label="The email" className="grid gap-2">
          <h3 className="type-heading text-text-1">The email</h3>
          <button
            type="button"
            data-testid="todo-detail-email"
            onClick={() => onOpenEmail(todo)}
            className="group/email grid gap-1.5 rounded-lg bg-card px-3.5 py-3 text-left hover:bg-subtle"
          >
            <span className="flex items-baseline gap-3">
              <span className="type-body min-w-0 flex-1 font-semibold text-text-1">
                {message ? message.subject || "(no subject)" : "Open the email"}
              </span>
              {message ? (
                <time
                  dateTime={message.date}
                  title={formatLongDate(message.date)}
                  className="type-meta shrink-0 text-text-2"
                >
                  <Received value={message.date} />
                </time>
              ) : null}
            </span>
            {quote ? (
              <span data-testid="todo-ask-quote" className="type-body text-text-1">
                &ldquo;{quote}&rdquo;
              </span>
            ) : message?.snippet ? (
              <span className="type-body line-clamp-3 text-text-2">{message.snippet}</span>
            ) : null}
          </button>
          {gate ? <p className="type-meta text-text-2">{gate}</p> : null}
        </section>
      ) : null}

      <More todo={todo} />
    </div>
  );
}

function ActionKey({
  id,
  onAction = false,
}: {
  id: Parameters<typeof shownShortcut>[0];
  onAction?: boolean;
}) {
  const keys = shownShortcut(id);
  return keys ? (
    <KeyChip decorative className={onAction ? "bg-white/20 text-action-foreground" : undefined}>
      {keys}
    </KeyChip>
  ) : null;
}

function Actions({
  todo,
  done,
  onDone,
  onRestore,
  onOpenEmail,
}: Pick<TodoDetailProps, "todo" | "done" | "onDone" | "onRestore" | "onOpenEmail">) {
  const choices = useClockLabel((now) =>
    snoozeChoices(now)
      .map((choice) => choice.id)
      .join(","),
  ).split(",");
  if (done) {
    return (
      <div className="flex flex-wrap gap-2">
        <Button size="sm" variant="secondary" onClick={() => onRestore(todo)}>
          Put back in Todos
        </Button>
        {todo.thread_id ? (
          <Button size="sm" variant="ghost" onClick={() => onOpenEmail(todo)}>
            Open the email
          </Button>
        ) : null}
      </div>
    );
  }
  return (
    <div className="grid gap-3">
      <div className="flex flex-wrap gap-2">
        <Button
          size="sm"
          variant="outline"
          className="border-transparent bg-selection hover:bg-selection"
          onClick={() => onDone(todo)}
        >
          <Check />
          Done
          <ActionKey id="todo.done" />
        </Button>
        {todo.thread_id ? (
          <Button size="sm" variant="secondary" onClick={() => onOpenEmail(todo)}>
            <Mail />
            Open email
            <ActionKey id="todo.open-email" />
          </Button>
        ) : null}
        <Button
          size="sm"
          variant="secondary"
          onClick={() => openMailDialog({ kind: "todo-edit", todo })}
        >
          <PenLine />
          Edit
          <ActionKey id="todo.edit" />
        </Button>
        <Button
          size="sm"
          variant="ghost"
          className="text-text-2"
          onClick={() => openMailDialog({ kind: "todo-correct", todo })}
        >
          <X />
          Not a to-do
          <ActionKey id="todo.dismiss" />
        </Button>
      </div>
      <div
        role="group"
        aria-label="Do it later"
        className="flex flex-wrap items-center gap-x-1 gap-y-1"
      >
        <span className="type-body mr-1.5 text-text-2">Snooze</span>
        {snoozeChoices(new Date())
          .filter((choice) => choices.includes(choice.id))
          .map((choice) => (
            <Button
              key={choice.id}
              size="sm"
              variant="ghost"
              data-testid={`todo-later-${choice.id}`}
              onClick={() => void putOff(todo, choice.preset)}
            >
              {choice.label}
              <ActionKey id={choice.action} />
            </Button>
          ))}
        <Button
          size="sm"
          variant="ghost"
          onClick={() => openMailDialog({ kind: "todo-schedule", todo })}
        >
          Pick a time
          <ActionKey id="todo.schedule" />
        </Button>
      </div>
    </div>
  );
}

function More({ todo }: { todo: Todo }) {
  const [open, setOpen] = useState(false);
  const seenEvidence = new Set([todo.why]);
  const fields = orderedFields(todo.fields).map((field) => {
    const evidence = field.evidence && !seenEvidence.has(field.evidence) ? field.evidence : null;
    if (evidence) seenEvidence.add(evidence);
    return { field, evidence };
  });
  return (
    <section aria-label="More about this to-do">
      <button
        type="button"
        aria-expanded={open}
        data-testid="todo-more"
        onClick={() => setOpen(!open)}
        className="type-body -ml-1 inline-flex min-h-7 pointer-coarse:min-h-11 items-center gap-1 rounded-md px-1 text-text-2 hover:text-text-1"
      >
        <ChevronRight aria-hidden className={cn("size-4", open && "rotate-90")} />
        How this to-do was made
      </button>
      {open ? (
        <div className="type-body mt-3 grid gap-4 text-text-2">
          {todo.next ? <p>{todo.next}</p> : null}
          <FieldSources fields={fields} />
          <MicrosoftTodoAction key={todo.id} todo={todo} />
        </div>
      ) : null}
    </section>
  );
}

function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <>
      <dt className="text-text-2">{label}</dt>
      <dd className="min-w-0 text-text-1">{children}</dd>
    </>
  );
}

function FieldSources({
  fields,
}: {
  fields: readonly { field: TodoField; evidence: string | null }[];
}) {
  if (fields.length === 0) return null;
  return (
    <dl className="grid grid-cols-[7rem_minmax(0,1fr)] gap-x-3 gap-y-1">
      {fields.map(({ field, evidence }) => (
        <Fact key={field.field} label={fieldLabel(field.field)}>
          <span>{field.source_label}</span>
          {evidence ? <span className="text-text-2">: &ldquo;{evidence}&rdquo;</span> : null}
          {field.checked ? null : (
            <span data-testid="todo-field-unchecked" className="type-meta ml-2 text-cue">
              not certain
            </span>
          )}
        </Fact>
      ))}
    </dl>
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
