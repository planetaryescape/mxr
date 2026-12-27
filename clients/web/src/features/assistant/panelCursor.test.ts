/* @vitest-environment jsdom */

import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { keepPanelCursor } from "./panelCursor";

let touch = false;
let stop: (() => void) | undefined;
let panel: HTMLElement;

beforeEach(() => {
  touch = false;
  vi.stubGlobal("matchMedia", () => ({ matches: touch }));
  document.body.innerHTML = `
    <main tabindex="-1">Mail</main>
    <aside tabindex="-1">
      <section tabindex="-1" data-keys-owner data-pending-card><p>Archive</p><label>Work</label><button>Apply</button></section>
      <button>Stop</button>
      <textarea aria-label="Message the assistant"></textarea>
    </aside>`;
  panel = document.querySelector("aside")!;
  stop = keepPanelCursor(panel);
});
afterEach(() => {
  stop?.();
  vi.unstubAllGlobals();
});

const find = (selector: string) => document.querySelector<HTMLElement>(selector)!;
const settled = () => new Promise((resolve) => setTimeout(resolve, 5));

test("the message box takes the cursor of a card that goes away", async () => {
  find("section").focus();
  find("section").remove();
  await settled();
  expect(find("textarea")).toHaveFocus();
});

test("a card that stays takes the cursor of its button", async () => {
  find("section button").focus();
  find("section button").remove();
  await settled();
  expect(find("section")).toHaveFocus();
});

test("the cursor stays away after the person takes it out of the panel", async () => {
  find("section").focus();
  find("section").blur();
  await settled();
  find("section").remove();
  await settled();
  expect(document.body).toHaveFocus();
  find("aside > button").focus();
  find("main").focus();
  await settled();
  find("aside > button").remove();
  await settled();
  expect(find("main")).toHaveFocus();
});

test("a button that takes no focus from a click still keeps the cursor in the panel", async () => {
  find("aside > button").click();
  await settled();
  expect(find("aside > button")).toHaveFocus();
  find("aside > button").remove();
  await settled();
  expect(find("textarea")).toHaveFocus();
});

test("a card that goes away after a click on the words around it gives the cursor to the message box", async () => {
  find("section").focus();
  find("section").remove();
  find("aside").focus();
  find("aside > button").click();
  await settled();
  find("aside > button").remove();
  await settled();
  expect(find("textarea")).toHaveFocus();
});

test("a click on the words of a card takes the keys away from it, and a click on a choice does not", () => {
  find("section").focus();
  find("section label").click();
  expect(find("section")).toHaveFocus();
  find("section p").click();
  expect(find("aside")).toHaveFocus();
});

test("a touch screen does not open its keyboard", async () => {
  touch = true;
  find("section").focus();
  find("section").remove();
  await settled();
  expect(find("textarea")).not.toHaveFocus();
});
