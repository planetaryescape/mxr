import { expect, test } from "vitest";

import type { Todo, TodoRunway } from "@/features/todo/api";

import { snoozedTodos } from "./SnoozedTodos";

const todo = (id: string, scheduled_for?: string) => ({ id, scheduled_for }) as Todo;

test("snoozed to-dos come from every band, soonest first, without those already back", () => {
  const runway = {
    now: [todo("back-already", "2026-12-20T09:00:00Z"), todo("never-snoozed")],
    coming_up: [{ label: "This week", todos: [todo("friday", "2026-12-26T09:00:00Z")] }],
    later: [todo("january", "2027-01-05T09:00:00Z")],
    whenever: [todo("tomorrow", "2026-12-25T09:00:00Z")],
    done_this_week: [todo("done", "2026-12-27T09:00:00Z")],
  } as unknown as TodoRunway;
  const ids = snoozedTodos(runway, new Date("2026-12-24T12:00:00Z")).map((item) => item.id);
  expect(ids).toEqual(["tomorrow", "friday", "january"]);
});
