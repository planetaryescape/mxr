import { firstName } from "@/features/thread/context/contextFormat";

import type { Todo, TodoField, TodoRunway } from "./api";

export type PrimaryAction =
  | {
      kind: "email";
      label: string;
      url: string;
      domain?: string;
      messageId?: string;
    }
  | { kind: "reply"; label: string; messageId: string }
  | { kind: "open"; label: string };

export function primaryAction(todo: Todo): PrimaryAction | null {
  const action = todo.action;
  if (action) {
    return {
      kind: "email",
      label: action.label,
      url: action.url,
      domain: action.domain ?? undefined,
      messageId: action.message_id ?? todo.source_message_id ?? undefined,
    };
  }
  if (todo.kind === "promise" && todo.source_message_id) {
    const who = todo.counterparty
      ? firstName({ display_name: todo.counterparty, email: "" })
      : null;
    return {
      kind: "reply",
      label: who ? `Reply to ${who}` : "Reply",
      messageId: todo.source_message_id,
    };
  }
  if (!todo.thread_id) return null;
  return {
    kind: "open",
    label: todo.kind === "rsvp" ? "Open the invite" : "Open email",
  };
}

export function rowParty(todo: Todo): string | null {
  if (todo.kind === "promise") return todo.person_label ?? todo.counterparty ?? null;
  return todo.counterparty ?? todo.person_label ?? null;
}

export function rowSecondary(todo: Todo): string | null {
  const who = rowParty(todo);
  const notice =
    todo.resolution?.status === "pending"
      ? "A later email may change this"
      : todo.looks_done
        ? `Looks done: ${todo.looks_done.reason}`
        : null;
  const quote = todo.fields.find((field) => field.field === "quote")?.evidence;
  return [notice, who, quote].filter(Boolean).join(" · ") || null;
}

const FIELD_LABELS: Record<string, string> = {
  title: "What",
  kind: "Kind",
  counterparty: "Who",
  amount: "Amount",
  due_at: "Due",
  act_by_at: "Act by",
  payment_details: "Payment details",
  payment_method: "Method",
  attachment: "Attachment",
  surface_at: "Shows up",
  relevant_until: "Lets go",
  action_url: "Link",
  event_start: "Event",
};

const FIELD_ORDER = Object.keys(FIELD_LABELS);

export function fieldLabel(field: string): string {
  return FIELD_LABELS[field] ?? field.replaceAll("_", " ");
}

export function orderedFields(fields: readonly TodoField[]): TodoField[] {
  const rank = (field: string) => {
    const index = FIELD_ORDER.indexOf(field);
    return index === -1 ? FIELD_ORDER.length : index;
  };
  return fields.toSorted((a, b) => rank(a.field) - rank(b.field));
}

export type Band = "now" | "coming" | "whenever" | "done";

export interface RunwayItem {
  todo: Todo;
  band: Band;
  group?: string;
}

export function runwayItems(
  runway: TodoRunway,
  open: { whenever: boolean; done: boolean },
  hidden: ReadonlySet<string> = new Set(),
): RunwayItem[] {
  const items: RunwayItem[] = [];
  const push = (todos: readonly Todo[], band: Band, group?: string) => {
    for (const todo of todos) if (!hidden.has(todo.id)) items.push({ todo, band, group });
  };
  push(runway.now, "now");
  for (const week of runway.coming_up) push(week.todos, "coming", week.label);
  push(runway.later, "coming", "Later");
  if (open.whenever) push(runway.whenever, "whenever");
  if (open.done) push(runway.done_this_week, "done");
  return items;
}

export function openCount(runway: TodoRunway): number {
  return (
    runway.now.length +
    runway.coming_up.reduce((sum, week) => sum + week.todos.length, 0) +
    runway.later.length +
    runway.whenever.length
  );
}

export function linkLine(todo: Todo): string | null {
  const domain = todo.action?.domain;
  return domain ? `The link in the email goes to ${domain}.` : null;
}
