import { Check, Info, Mail, RotateCcw } from "lucide-react";
import { memo, useEffect, useRef, type ReactNode } from "react";

import { ModeMarks } from "@/components/ModeMark";
import { Row, RowVerb, type LampVia } from "@/components/Row";
import { Checkbox } from "@/components/ui/checkbox";
import { otherModes, type ThreadModes } from "@/features/modes/membership";
import { useMarkRowSeen } from "@/features/modes/rowSeen";
import { useClockLabel } from "@/lib/minuteClock";
import { shownShortcut, withKey } from "@/lib/actions/definition";
import { cn } from "@/lib/utils";

import type { Todo } from "./api";
import { TodoDetail } from "./TodoDetail";
import { dueFace, URGENCY_CLASS, whenLabel, type Urgency } from "./todoFacts";
import { rowSecondary, type Band } from "./todoRows";
import { useTodoHidden } from "./todoVerbs";
import { useKeymapVersion } from "@/state/keymapStore";

export interface TodoRowProps {
  todo: Todo;
  band: Band;
  index: number;
  lit: boolean;
  via: LampVia;
  details: boolean;
  touch?: boolean;
  modes?: ThreadModes;
  onSelect: (todo: Todo) => void;
  onDone: (todo: Todo, via: LampVia) => void;
  onRestore: (todo: Todo) => void;
  onOpenEmail: (todo: Todo) => void;
  onToggleDetails: (todo: Todo) => void;
  onOpenResolution: (todo: Todo, threadId: string, messageId: string) => void;
  hint?: ReactNode;
}

export const TodoRow = memo(function TodoRow({
  todo,
  band,
  index,
  lit,
  via,
  details,
  touch = false,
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
  const [urgency, dueText] = useClockLabel((now) => {
    const due = dueFace(todo, now);
    return `${due.urgency}|${due.text}`;
  }).split("|") as [Urgency, string];
  const secondary = rowSecondary(todo);
  const done = band === "done";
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
      wrap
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
        <span
          data-testid="todo-title"
          className={done ? "text-text-3 line-through" : "text-text-1"}
        >
          {todo.title}
        </span>
      }
      secondary={secondary ? <span data-testid="todo-secondary">{secondary}</span> : null}
      trail={<ModeMarks modes={otherModes(modes, "todo")} />}
      time={
        <span className="grid justify-items-end gap-0.5">
          {todo.amount ? (
            <span
              data-testid="todo-amount"
              className={cn("type-body", done ? "text-text-3" : "text-text-1")}
            >
              {todo.amount.display}
            </span>
          ) : null}
          {dueText ? (
            <span
              data-testid="todo-when"
              title={whenLabel(todo)}
              className={done ? "text-text-3" : URGENCY_CLASS[urgency]}
            >
              {dueText}
            </span>
          ) : null}
        </span>
      }
      verbs={
        touch ? undefined : done ? (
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
                className="@max-xl/list:hidden"
                keys={shownShortcut("todo.open-email")}
                label="email"
                Icon={Mail}
                onClick={() => onOpenEmail(todo)}
              />
            ) : null}
            <RowVerb
              className="@max-xl/list:hidden"
              label="details"
              Icon={Info}
              onClick={() => onToggleDetails(todo)}
            />
          </>
        )
      }
      hint={
        <>
          {details ? (
            <TodoDetail
              inline
              todo={todo}
              done={done}
              onDone={(ticked) => onDone(ticked, "pointer")}
              onRestore={onRestore}
              onOpenEmail={onOpenEmail}
              onOpenResolution={onOpenResolution}
            />
          ) : null}
          {hint}
        </>
      }
    />
  );
});
