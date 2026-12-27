import { expect, test } from "vitest";

import { todoFixture } from "./testing";
import { dueFace, isPastDue } from "./todoFacts";

const now = new Date("2026-12-23T10:00:00");

test("a snoozed to-do keeps its due date beside the day it comes back", () => {
  const todo = todoFixture({
    due_at: "2026-12-30T12:00:00",
    scheduled_for: "2026-12-28T09:00:00",
  });
  const face = dueFace(todo, now);
  expect(face.text).toMatch(/^Due .+ · Back Monday$/);
  expect(face.urgency).toBe("later");
});

test("a to-do that comes back after it is due stands out", () => {
  const todo = todoFixture({
    due_at: "2026-12-27T12:00:00",
    scheduled_for: "2026-12-28T09:00:00",
  });
  expect(dueFace(todo, now)).toEqual({ text: "Due Sunday · Back Monday", urgency: "soon" });
  expect(isPastDue(todo, "2026-12-28T09:00:00")).toBe(true);
  expect(isPastDue(todo, "2026-12-26T09:00:00")).toBe(false);
});

test("a snoozed to-do with no due date only says when it comes back", () => {
  const todo = todoFixture({
    due_at: null,
    act_by_at: null,
    when_label: "no date",
    scheduled_for: "2026-12-28T09:00:00",
  });
  expect(dueFace(todo, now)).toEqual({ text: "Back Monday", urgency: "later" });
  expect(isPastDue(todo, "2027-12-28T09:00:00")).toBe(false);
});
