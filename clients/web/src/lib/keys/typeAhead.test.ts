/* @vitest-environment jsdom */

import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { dropTypeAhead, holdTypeAhead } from "./typeAhead";

function press(key: string): KeyboardEvent {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
  document.body.dispatchEvent(event);
  return event;
}

function openField(): HTMLTextAreaElement {
  const field = document.createElement("textarea");
  document.body.append(field);
  field.focus();
  return field;
}

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  dropTypeAhead();
  document.body.replaceChildren();
  vi.useRealTimers();
});

test("a longer hold keeps words typed before a slow field takes focus", () => {
  holdTypeAhead(10_000);
  press("h");
  vi.advanceTimersByTime(3_000);
  press("i");

  expect(openField().value).toBe("hi");
});

test.each([
  ["Escape", () => press("Escape")],
  ["a click", () => document.body.dispatchEvent(new Event("pointerdown", { bubbles: true }))],
  ["closing", dropTypeAhead],
])("%s gives the keys back to the page", (_name, leave) => {
  holdTypeAhead(10_000);
  press("h");
  leave();

  expect(press("e").defaultPrevented).toBe(false);
  expect(openField().value).toBe("");
});
