/* @vitest-environment jsdom */
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { SelectionSearch } from "./SelectionSearch";
import { TooltipProvider } from "@/components/ui/tooltip";
import { returnFocusFromFrame } from "@/features/thread/messageFrameFocus";

let words = new DOMRect(100, 200, 80, 20);
let stop = () => {};

beforeEach(() => {
  vi.useFakeTimers();
  words = new DOMRect(100, 200, 80, 20);
});
afterEach(() => {
  cleanup();
  stop();
  stop = () => {};
  document.getSelection()?.removeAllRanges();
  document.body.innerHTML = "";
  vi.useRealTimers();
});

function rectOf(view: Window & typeof globalThis): void {
  view.Range.prototype.getBoundingClientRect = () => words;
}

function openMessage(): Document {
  const frame = document.body.appendChild(document.createElement("iframe"));
  const inside = frame.contentDocument!;
  inside.body.innerHTML = '<a href="#more">More</a><p>Launch checklist</p>';
  rectOf(inside.defaultView!);
  stop = returnFocusFromFrame(frame);
  inside.querySelector("a")!.focus();
  frame.focus();
  window.dispatchEvent(new Event("blur"));
  return inside;
}

const later = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const button = () => screen.queryByRole("button", { name: /Search/ });

test("text selected in an email long after a link took focus still offers Search", async () => {
  render(<SelectionSearch />, { wrapper: TooltipProvider });
  const inside = openMessage();
  await later(30_000);
  expect(button()).toBeNull();
  inside.getSelection()!.selectAllChildren(inside.querySelector("p")!);
  await later(1_000);
  expect(button()).toBeInTheDocument();
});

test("the button follows a selection that a resize makes wider", async () => {
  rectOf(window);
  const line = document.body.appendChild(document.createElement("p"));
  line.textContent = "Launch checklist";
  render(<SelectionSearch />, { wrapper: TooltipProvider });
  document.getSelection()!.selectAllChildren(line);
  document.dispatchEvent(new Event("selectionchange"));
  await later(1_000);
  const before = screen.getByRole("toolbar").style.cssText;
  words = new DOMRect(100, 200, 400, 60);
  act(() => void window.dispatchEvent(new Event("resize")));
  expect(screen.getByRole("toolbar").style.cssText).not.toBe(before);
});
