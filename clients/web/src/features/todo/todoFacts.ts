import {
  CalendarCheck,
  CircleCheck,
  CreditCard,
  FileText,
  House,
  MessageCircle,
  PenLine,
  Receipt,
  RefreshCw,
  ShieldCheck,
  Undo2,
  type LucideIcon,
} from "lucide-react";

import type { Todo } from "./api";

export interface TodoKindFace {
  label: string;
  Icon: LucideIcon;
}

const KINDS: Record<string, TodoKindFace> = {
  bill: { label: "Bill", Icon: Receipt },
  payment_failed: { label: "Failed payment", Icon: CreditCard },
  renewal: { label: "Renewal", Icon: RefreshCw },
  document: { label: "Document", Icon: FileText },
  lease: { label: "Lease", Icon: House },
  return: { label: "Return", Icon: Undo2 },
  rsvp: { label: "Invitation", Icon: CalendarCheck },
  verify: { label: "Security", Icon: ShieldCheck },
  sign: { label: "Signature", Icon: PenLine },
  promise: { label: "Your promise", Icon: MessageCircle },
};

const TASK: TodoKindFace = { label: "Task", Icon: CircleCheck };

export function kindFace(kind: string): TodoKindFace {
  return KINDS[kind] ?? TASK;
}

const PAYMENT_KINDS = new Set(["bill", "payment_failed", "renewal"]);

export function mayHavePayment(todo: Todo): boolean {
  return PAYMENT_KINDS.has(todo.kind) || Boolean(todo.amount);
}

export type Urgency = "overdue" | "soon" | "later" | "none";

export interface DueFace {
  text: string;
  urgency: Urgency;
}

const WEEKDAY = new Intl.DateTimeFormat(undefined, { weekday: "long" });
const DAY = new Intl.DateTimeFormat(undefined, {
  day: "numeric",
  month: "short",
});
const DAY_YEAR = new Intl.DateTimeFormat(undefined, {
  day: "numeric",
  month: "short",
  year: "numeric",
});

const midnight = (date: Date) =>
  new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();

function dayWords(date: Date, now: Date): string {
  const days = Math.round((midnight(date) - midnight(now)) / 86_400_000);
  if (days === 0) return "today";
  if (days === 1) return "tomorrow";
  if (days > 1 && days < 7) return WEEKDAY.format(date);
  return (date.getFullYear() === now.getFullYear() ? DAY : DAY_YEAR).format(date);
}

export function dueFace(todo: Todo, now: Date): DueFace {
  const snoozed = todo.scheduled_for ? new Date(todo.scheduled_for) : null;
  if (snoozed && snoozed > now) return { text: `Back ${dayWords(snoozed, now)}`, urgency: "later" };
  const value = todo.due_at ?? todo.act_by_at;
  if (!value) {
    return todo.when_label && todo.when_label !== "no date"
      ? { text: todo.when_label, urgency: "later" }
      : { text: "", urgency: "none" };
  }
  const due = new Date(value);
  const days = Math.round((midnight(due) - midnight(now)) / 86_400_000);
  if (todo.overdue || days < 0) {
    const late = Math.max(0, -days);
    return {
      text: late === 0 ? "Overdue today" : `Overdue ${late} ${late === 1 ? "day" : "days"}`,
      urgency: "overdue",
    };
  }
  return {
    text: `Due ${dayWords(due, now)}`,
    urgency: days <= 1 ? "soon" : "later",
  };
}

export const URGENCY_CLASS: Record<Urgency, string> = {
  overdue: "text-danger",
  soon: "text-cue",
  later: "text-text-2",
  none: "text-text-2",
};

export function groupLabel(label: string): string {
  return label.replace(/^wk of /, "Week of ");
}

export interface SnoozeChoice {
  id: string;
  action: string;
  label: string;
  when: string;
}

export const SNOOZE_CHOICES: readonly SnoozeChoice[] = [
  {
    id: "evening",
    action: "todo.later-evening",
    label: "This evening",
    when: "tonight",
  },
  {
    id: "tomorrow",
    action: "todo.later-tomorrow",
    label: "Tomorrow",
    when: "tomorrow",
  },
  { id: "days", action: "todo.later-days", label: "In 3 days", when: "in 3d" },
  { id: "week", action: "todo.later-week", label: "Next week", when: "monday" },
];

export function snoozeChoices(now: Date): readonly SnoozeChoice[] {
  return now.getHours() < 17
    ? SNOOZE_CHOICES
    : SNOOZE_CHOICES.filter((choice) => choice.id !== "evening");
}

const DUE_DAY = new Intl.DateTimeFormat(undefined, {
  weekday: "long",
  day: "numeric",
  month: "long",
  year: "numeric",
});
const DUE_TIME = new Intl.DateTimeFormat(undefined, {
  hour: "numeric",
  minute: "2-digit",
});

export function dueDate(value: string): string {
  const due = new Date(value);
  const wholeDay =
    (due.getHours() === 23 && due.getMinutes() === 59) ||
    (due.getHours() === 0 && due.getMinutes() === 0);
  return wholeDay ? DUE_DAY.format(due) : `${DUE_DAY.format(due)}, ${DUE_TIME.format(due)}`;
}
