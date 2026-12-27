/* @vitest-environment jsdom */

import { fireEvent } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { ActionRegistry } from "@/lib/actions/registry";
import type { Action } from "@/lib/actions/types";

import { installKeyDispatcher } from "./dispatcher";
import { focusActivePane } from "./focusPane";
import { leaveLetter, returnWhenLost, typesOutsideLetter } from "./letterFocus";

const archive = vi.fn<() => void>();
const heard = vi.fn<(key: string) => void>();
let uninstall: () => void;

const byId = (id: string) => document.getElementById(id)!;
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
    <input id="search" />
    <div id="list" data-active-pane="true" tabindex="-1">
      <div data-compose-surface>
        <input id="to" />
        <div id="text" class="cm-content" contenteditable="true" tabindex="0"></div>
        <button id="attach">Attach</button>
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

test("a click on the letter that puts the focus on the list around it keeps the letter", () => {
  byId("text").focus();
  fireEvent.pointerDown(byId("attach"));
  byId("list").focus();
  fireEvent.keyDown(byId("list"), { key: "e" });
  expect(byId("text")).toHaveFocus();
  fireEvent.pointerDown(byId("attach"));
  byId("list").focus();
  returnWhenLost();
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

test("a button that turns off gives the cursor back, and a search field keeps it", () => {
  byId("text").focus();
  byId("attach").focus();
  byId("attach").setAttribute("disabled", "");
  returnWhenLost();
  expect(byId("text")).toHaveFocus();
  byId("search").focus();
  returnWhenLost();
  expect(byId("search")).toHaveFocus();
  expect(typesOutsideLetter()).toBe(true);
});
