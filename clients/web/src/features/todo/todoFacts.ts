import {
  formatCalendarDay,
  formatDay,
  formatDayTime,
  formatLongWeekday,
  startOfDay,
} from "@/lib/format";
import { inReaderClock } from "@/lib/readerClock";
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
import type { LaterPreset } from "./todoVerbs";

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

function dayWords(date: Date, now: Date): string {
  const days = Math.round((startOfDay(date) - startOfDay(now)) / 86_400_000);
  if (days === 0) return "today";
  if (days === 1) return "tomorrow";
  if (days > 1 && days < 7) return formatLongWeekday(date);
  return formatCalendarDay(date, now);
}

export function dueFace(todo: Todo, now: Date): DueFace {
  const snoozed = todo.scheduled_for ? new Date(todo.scheduled_for) : null;
  if (snoozed && snoozed > now) {
    const back = `Back ${dayWords(snoozed, now)}`;
    const due = deadlineFace(todo, now);
    if (due.urgency === "none") return { text: back, urgency: "later" };
    const missed = isPastDue(todo, snoozed.toISOString());
    return {
      text: `${due.text} · ${back}`,
      urgency: missed && due.urgency === "later" ? "soon" : due.urgency,
    };
  }
  return deadlineFace(todo, now);
}

export function isPastDue(todo: Todo, until: string): boolean {
  const due = todo.due_at ?? todo.act_by_at;
  return due ? new Date(until).getTime() > new Date(due).getTime() : false;
}

export function whenLabel(todo: Todo): string {
  return inReaderClock(todo.when_label, todo.clock_times);
}

function deadlineFace(todo: Todo, now: Date): DueFace {
  const value = todo.due_at ?? todo.act_by_at;
  if (!value) {
    return todo.when_label && todo.when_label !== "no date"
      ? { text: whenLabel(todo), urgency: "later" }
      : { text: "", urgency: "none" };
  }
  const due = new Date(value);
  const days = Math.round((startOfDay(due) - startOfDay(now)) / 86_400_000);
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
  return label.replace(/^wk of /, "Do in the week of ");
}

export interface SnoozeChoice {
  id: string;
  action: string;
  label: string;
  preset: LaterPreset;
}

export const SNOOZE_CHOICES: readonly SnoozeChoice[] = [
  {
    id: "evening",
    action: "todo.later-evening",
    label: "This evening",
    preset: "tonight",
  },
  {
    id: "tomorrow",
    action: "todo.later-tomorrow",
    label: "Tomorrow",
    preset: "tomorrow",
  },
  { id: "days", action: "todo.later-days", label: "In 3 days", preset: "in_3_days" },
  { id: "week", action: "todo.later-week", label: "Next week", preset: "monday" },
];

export function snoozeChoices(now: Date): readonly SnoozeChoice[] {
  return now.getHours() < 17
    ? SNOOZE_CHOICES
    : SNOOZE_CHOICES.filter((choice) => choice.id !== "evening");
}

export function dueDate(value: string): string {
  const due = new Date(value);
  const wholeDay =
    (due.getHours() === 23 && due.getMinutes() === 59) ||
    (due.getHours() === 0 && due.getMinutes() === 0);
  return wholeDay ? formatDay(due) : formatDayTime(due);
}
