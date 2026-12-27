import { fireEvent } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { ActionRegistry } from "@/lib/actions/registry";
import type { ActionGroup, RunAction } from "@/lib/actions/types";

import { installKeyDispatcher } from "./dispatcher";

let registry: ActionRegistry;
let ready: boolean;
let finishLoading: () => void;
let failLoading: () => void;
let uninstall: () => void;
let log: string[];

function action(id: string, group: ActionGroup, shortcut: string): RunAction {
  return { id, label: id, group, shortcut, run: () => void log.push(id) };
}

async function settle(): Promise<void> {
  await Promise.resolve();
  await Promise.resolve();
  await Promise.resolve();
}

async function load(): Promise<void> {
  registry.define(action("messages.down", "Move", "j"));
  registry.define(action("messages.done", "Triage", "e"));
  registry.define(action("nav.inbox", "Navigate", "g i"));
  ready = true;
  finishLoading();
  await settle();
}

beforeEach(() => {
  registry = new ActionRegistry();
  ready = false;
  log = [];
  const loading = new Promise<void>((resolve, reject) => {
    finishLoading = resolve;
    failLoading = () => reject(new Error("no key list"));
  });
  uninstall = installKeyDispatcher(window, {
    registry,
    context: () => ({
      path: "/messages",
      activePane: "mailbox",
      scopes: ["global"],
      selectionCount: 0,
      accountCount: 1,
      hasFocusedThread: false,
      isFirstAccountOnly: true,
    }),
    early: { ready: () => ready, load: () => loading, isBound: (token) => "jeg".includes(token) },
    mac: false,
  });
});

afterEach(() => {
  uninstall();
  vi.useRealTimers();
});

test("keys pressed before the key list loads run in order once it has", async () => {
  fireEvent.keyDown(document.body, { key: "j" });
  fireEvent.keyDown(document.body, { key: "j" });
  fireEvent.keyDown(document.body, { key: "g" });
  fireEvent.keyDown(document.body, { key: "i" });
  expect(log).toEqual([]);
  await load();
  expect(log).toEqual(["messages.down", "messages.down", "nav.inbox"]);
});

test("an early key that changes mail is dropped with every key after it", async () => {
  fireEvent.keyDown(document.body, { key: "j" });
  fireEvent.keyDown(document.body, { key: "e" });
  fireEvent.keyDown(document.body, { key: "j" });
  await load();
  expect(log).toEqual(["messages.down"]);
});

test("letters typed straight after a lost key are not commands, until a pause", async () => {
  vi.useFakeTimers({ toFake: ["Date"] });
  const press = (key: string, after: number) => {
    vi.setSystemTime(Date.now() + after);
    fireEvent.keyDown(document.body, { key });
  };
  press("e", 0);
  await load();
  press("j", 400);
  press("e", 900);
  press("j", 900);
  expect(log).toEqual([]);
  press("j", 1000);
  press("e", 100);
  expect(log).toEqual(["messages.down", "messages.done"]);
});

test("a typing mistake put right after a lost key deletes no mail", async () => {
  fireEvent.keyDown(document.body, { key: "e" });
  await load();
  for (const key of ["j", "Backspace", "e", "ArrowLeft", "e", "Enter", "j"])
    fireEvent.keyDown(document.body, { key });
  expect(log).toEqual([]);
});

test.each([
  ["a word", { altKey: true }],
  ["the line", { metaKey: true }],
  ["a word on Linux", { ctrlKey: true }],
])("deleting %s right after a lost key is still typing", async (_what, held) => {
  fireEvent.keyDown(document.body, { key: "e" });
  await load();
  fireEvent.keyDown(document.body, { key: "j" });
  fireEvent.keyDown(document.body, { key: "Backspace", ...held });
  fireEvent.keyDown(document.body, { key: "a", metaKey: true });
  fireEvent.keyDown(document.body, { key: "Backspace" });
  fireEvent.keyDown(document.body, { key: "j" });
  expect(log).toEqual([]);
});

test("a jump to the end of the line after a lost key is still typing", async () => {
  fireEvent.keyDown(document.body, { key: "e" });
  await load();
  fireEvent.keyDown(document.body, { key: "j" });
  fireEvent.keyDown(document.body, { key: "Control", ctrlKey: true });
  fireEvent.keyDown(document.body, { key: "e", ctrlKey: true });
  fireEvent.keyDown(document.body, { key: "j" });
  expect(log).toEqual([]);
});

test("a click ends the wait after a lost key", async () => {
  fireEvent.keyDown(document.body, { key: "e" });
  await load();
  fireEvent.pointerDown(document.body);
  fireEvent.keyDown(document.body, { key: "j" });
  expect(log).toEqual(["messages.down"]);
});

test("a click before the key list loads drops the early keys", async () => {
  fireEvent.keyDown(document.body, { key: "j" });
  fireEvent.pointerDown(document.body);
  await load();
  expect(log).toEqual([]);
});

test("early keys are forgotten after three seconds", async () => {
  vi.useFakeTimers({ toFake: ["Date"] });
  fireEvent.keyDown(document.body, { key: "j" });
  vi.setSystemTime(Date.now() + 3001);
  await load();
  expect(log).toEqual([]);
});

test("early keys are forgotten when the key list fails to load", async () => {
  fireEvent.keyDown(document.body, { key: "j" });
  failLoading();
  await settle();
  await load();
  expect(log).toEqual([]);
});

test("a key that no action uses keeps its normal effect", () => {
  expect(fireEvent.keyDown(document.body, { key: "Tab" })).toBe(true);
  expect(fireEvent.keyDown(document.body, { key: "j" })).toBe(false);
});
