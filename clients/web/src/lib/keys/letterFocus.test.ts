/* @vitest-environment jsdom */

import { fireEvent } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { ActionRegistry } from "@/lib/actions/registry";
import type { Action } from "@/lib/actions/types";

import { installKeyDispatcher } from "./dispatcher";
import { focusActivePane } from "./focusPane";
import {
  leaveLetter,
  returnFromPanel,
  returnWhenControlGoes,
  typesOutsideLetter,
} from "./letterFocus";

const archive = vi.fn<() => void>();
const heard = vi.fn<(key: string) => void>();
let uninstall: () => void;

const byId = (id: string) => document.getElementById(id)!;
const settle = () => new Promise((resolve) => setTimeout(resolve, 5));
const lose = () => {
  if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
};
const box = (state: string) =>
  `<div role="alertdialog" data-state="${state}"><button id="answer">Cancel</button></div>`;

beforeEach(() => {
  const registry = new ActionRegistry();
  registry.define({
    id: "mail.archive",
    label: "Archive",
    group: "Mail",
    shortcut: "e",
    run: archive,
  } as Action);
  document.body.innerHTML = `
    <aside class="app-shell-rightrail"><textarea id="ask"></textarea></aside>
    <aside aria-label="Assistant" tabindex="-1">
      <section id="card" tabindex="-1" data-keys-owner></section>
      <button id="model">Model</button>
      <textarea id="message" aria-label="Message the assistant"></textarea>
    </aside>
    <header class="app-shell-topbar"><button id="help">Help</button></header>
    <nav class="app-shell-sidebar"><button id="find">Search</button></nav>
    <footer class="app-shell-statusbar"><button id="keys">All keys</button></footer>
    <ol data-sonner-toaster tabindex="-1">
      <li id="toast" tabindex="0"><span id="words">Archived</span><button id="undo">Undo</button></li>
    </ol>
    <input id="search" />
    <div id="list" data-active-pane="true" tabindex="-1">
      <div data-compose-surface>
        <input id="to" />
        <div id="text" class="cm-content" contenteditable="true" tabindex="0"></div>
        <button id="attach">Attach</button>
        <div role="toolbar"><button id="bold">Bold</button></div>
      </div>
    </div>`;
  byId("text").addEventListener("keydown", (event) => heard(event.key));
  uninstall = installKeyDispatcher(window, {
    registry,
    context: () => ({
      path: "/m/inbox",
      activePane: "mailbox",
      scopes: ["global"],
      selectionCount: 0,
      accountCount: 1,
      hasFocusedThread: false,
      isFirstAccountOnly: true,
    }),
  });
});

afterEach(() => {
  uninstall();
  archive.mockReset();
  heard.mockReset();
  document.body.innerHTML = "";
});

test("a key goes back to the letter when its control took the cursor away", () => {
  byId("text").focus();
  lose();
  expect(fireEvent.keyDown(document.body, { key: "e" })).toBe(true);
  expect(byId("text")).toHaveFocus();
  expect(heard).toHaveBeenCalledExactlyOnceWith("e");
  expect(archive).not.toHaveBeenCalled();
});

test("the cursor goes back to the field that had it", () => {
  byId("to").focus();
  lose();
  fireEvent.keyDown(document.body, { key: "e" });
  expect(byId("to")).toHaveFocus();
});

test("a key typed while a question closes goes to the letter, and to nothing while it is open", () => {
  byId("text").focus();
  document.body.insertAdjacentHTML("beforeend", box("open"));
  byId("answer").focus();
  fireEvent.keyDown(byId("answer"), { key: "e" });
  expect(byId("answer")).toHaveFocus();
  byId("answer").parentElement!.dataset.state = "closed";
  fireEvent.keyDown(byId("answer"), { key: "e" });
  expect(byId("text")).toHaveFocus();
  expect(archive).not.toHaveBeenCalled();
});

test("words typed on a button of the letter go into its text, and Space stays with the button", () => {
  byId("text").focus();
  byId("attach").focus();
  fireEvent.keyDown(byId("attach"), { key: " " });
  expect(byId("attach")).toHaveFocus();
  fireEvent.keyDown(byId("attach"), { key: "e" });
  expect(byId("text")).toHaveFocus();
});

test("the page has its keys again when the person goes to the list, clicks it or leaves the text", () => {
  const goes = [
    () => byId("list").focus(),
    () => {
      fireEvent.pointerDown(byId("list"));
      lose();
    },
    () => {
      leaveLetter();
      lose();
    },
  ];
  for (const go of goes) {
    byId("text").focus();
    go();
    fireEvent.keyDown(document.activeElement!, { key: "e" });
  }
  expect(archive).toHaveBeenCalledTimes(goes.length);
  expect(heard).not.toHaveBeenCalled();
});

test("a click on the letter that puts the focus on the list around it keeps the letter", async () => {
  byId("text").focus();
  fireEvent.pointerDown(byId("attach"));
  byId("list").focus();
  fireEvent.keyDown(byId("list"), { key: "e" });
  expect(byId("text")).toHaveFocus();
  fireEvent.pointerDown(byId("attach"));
  byId("list").focus();
  returnWhenControlGoes();
  await settle();
  expect(byId("text")).toHaveFocus();
  expect(archive).not.toHaveBeenCalled();
});

test("a panel beside the letter gives the cursor back to it", () => {
  byId("text").focus();
  byId("ask").focus();
  focusActivePane();
  expect(byId("text")).toHaveFocus();
});

test("a letter that cannot change takes no keys", () => {
  byId("text").focus();
  byId("text").setAttribute("contenteditable", "false");
  lose();
  fireEvent.keyDown(document.body, { key: "e" });
  expect(archive).toHaveBeenCalledTimes(1);
});

test("a letter that changes its recipients keeps its keys from the page", () => {
  byId("text").focus();
  byId("text").setAttribute("contenteditable", "false");
  byId("text").setAttribute("inert", "");
  lose();
  expect(fireEvent.keyDown(document.body, { key: "e" })).toBe(false);
  expect(archive).not.toHaveBeenCalled();
});

test("a button that turns off gives the cursor back, and a search field keeps it", async () => {
  byId("text").focus();
  byId("attach").focus();
  byId("attach").setAttribute("disabled", "");
  returnWhenControlGoes();
  await settle();
  expect(byId("text")).toHaveFocus();
  byId("search").focus();
  returnWhenControlGoes();
  await settle();
  expect(byId("search")).toHaveFocus();
  expect(typesOutsideLetter()).toBe(true);
});

test("a move from one field of the letter to the next is not a lost cursor", async () => {
  byId("to").focus();
  byId("to").addEventListener("blur", () => returnWhenControlGoes());
  byId("to").blur();
  byId("text").focus();
  await settle();
  expect(byId("text")).toHaveFocus();
});

test("a click on the words of a toast gives the cursor back to the letter", () => {
  byId("text").focus();
  fireEvent.pointerDown(byId("words"));
  byId("toast").focus();
  fireEvent.click(byId("words"));
  expect(byId("text")).toHaveFocus();
});

test("selected words of a toast can be copied, and the next word goes into the letter", async () => {
  byId("text").focus();
  byId("toast").focus();
  document.getSelection()!.selectAllChildren(byId("words"));
  fireEvent.click(byId("words"));
  returnWhenControlGoes();
  await settle();
  fireEvent.keyDown(byId("toast"), { key: "c", metaKey: true });
  expect(byId("toast")).toHaveFocus();
  fireEvent.keyDown(byId("toast"), { key: "e" });
  expect(byId("text")).toHaveFocus();
  expect(archive).not.toHaveBeenCalled();
});

test.each(["search", "message"])(
  "a click on the words of a toast leaves the cursor in the field that had it: %s",
  async (id) => {
    byId(id).focus();
    fireEvent.pointerDown(byId("words"));
    byId("toast").focus();
    fireEvent.click(byId("words"));
    expect(byId(id)).toHaveFocus();
    fireEvent.pointerDown(byId("words"));
    byId("toast").focus();
    document.getSelection()?.selectAllChildren(byId("words"));
    fireEvent.click(byId("words"));
    expect(byId("toast")).toHaveFocus();
    fireEvent.keyDown(byId("toast"), { key: "e" });
    expect(byId(id)).toHaveFocus();
    expect(archive).not.toHaveBeenCalled();
    byId("list").focus();
    fireEvent.pointerDown(byId("words"));
    byId("toast").focus();
    fireEvent.click(byId("words"));
    fireEvent.keyDown(byId("toast"), { key: "e" });
    expect(archive).toHaveBeenCalledOnce();
  },
);

test("words typed on a button of the assistant go into its message box", () => {
  byId("model").focus();
  fireEvent.keyDown(byId("model"), { key: "Backspace" });
  expect(byId("model")).toHaveFocus();
  fireEvent.keyDown(byId("model"), { key: "e" });
  expect(byId("message")).toHaveFocus();
  expect(archive).not.toHaveBeenCalled();
});

test("words typed after a click on the words of an answer go into the message box", () => {
  const panel = byId("message").parentElement!;
  panel.focus();
  fireEvent.keyDown(panel, { key: "c", metaKey: true });
  expect(panel).toHaveFocus();
  byId("card").focus();
  fireEvent.keyDown(byId("card"), { key: "y" });
  expect(byId("card")).toHaveFocus();
  panel.focus();
  fireEvent.keyDown(panel, { key: "m" });
  expect(byId("message")).toHaveFocus();
});

test("words typed while a menu of the assistant closes go into its message box", () => {
  document.body.insertAdjacentHTML(
    "beforeend",
    '<div role="menu" data-state="closed" aria-labelledby="model"><div id="item" tabindex="-1"></div></div>',
  );
  byId("item").focus();
  fireEvent.keyDown(byId("item"), { key: "e" });
  expect(byId("message")).toHaveFocus();
  expect(archive).not.toHaveBeenCalled();
});

test("words typed on the formatting bar go into the text, not into the field before it", () => {
  byId("to").focus();
  byId("bold").focus();
  fireEvent.keyDown(byId("bold"), { key: "e" });
  expect(byId("text")).toHaveFocus();
});

test.each(["help", "find", "keys"])(
  "the %s button around the page leaves the letter its cursor",
  (id) => {
    byId("text").focus();
    fireEvent.pointerDown(byId(id));
    byId(id).focus();
    fireEvent.keyDown(byId(id), { key: "e" });
    expect(archive).not.toHaveBeenCalled();
    expect(heard).toHaveBeenCalledWith("e");
    expect(byId("text")).toHaveFocus();
  },
);

test("a new letter without an address gives the cursor to To first", () => {
  byId("to").setAttribute("placeholder", "To…");
  fireEvent.pointerDown(byId("attach"));
  lose();
  fireEvent.keyDown(document.body, { key: "n" });
  expect(byId("to")).toHaveFocus();
});

test("a save does not move a cursor that the person put away", async () => {
  byId("text").focus();
  lose();
  returnWhenControlGoes();
  await settle();
  expect(document.body).toHaveFocus();
});

test("a control that goes away gives the cursor back to the text", async () => {
  byId("text").focus();
  byId("attach").focus();
  byId("attach").remove();
  returnWhenControlGoes();
  await settle();
  expect(byId("text")).toHaveFocus();
});

test("a panel that closes gives the cursor back to the letter", async () => {
  byId("text").focus();
  byId("message").focus();
  byId("message").remove();
  returnFromPanel();
  await settle();
  expect(byId("text")).toHaveFocus();
});

test("a page key right after clicking close on a letter goes to the page, not the draft", () => {
  const surface = document.querySelector("[data-compose-surface]")!;
  byId("text").focus();
  byId("attach").focus();
  surface.setAttribute("data-closing", "");
  leaveLetter();
  fireEvent.keyDown(byId("attach"), { key: "e" });
  expect(archive).toHaveBeenCalledOnce();
  expect(heard).not.toHaveBeenCalled();
});

test("typing after opening a passive status-bar popover routes back to the open reply", () => {
  document.body.insertAdjacentHTML(
    "beforeend",
    '<div role="dialog" data-state="open" data-passive-popover=""><button id="arrival">Recent</button></div>',
  );
  byId("text").focus();
  byId("arrival").focus();
  fireEvent.keyDown(byId("arrival"), { key: "e" });
  expect(byId("text")).toHaveFocus();
  expect(heard).toHaveBeenCalledExactlyOnceWith("e");
  expect(archive).not.toHaveBeenCalled();
});
