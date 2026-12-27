import { fireEvent } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { todoActions } from "@/features/todo/actions";
import { fromDefinition } from "@/lib/actions/definition";
import { ActionRegistry } from "@/lib/actions/registry";
import type { Action, ActionContext, ActionScope } from "@/lib/actions/types";

import { setController } from "./controllers";
import { installKeyDispatcher } from "./dispatcher";
import type { LostLetter } from "./earlyKeys";

const ALL_SCOPES: ActionScope[] = ["global", "sidebar", "list", "reader", "screener", "todo"];

function ctxWith(scopes: ActionScope[]): ActionContext {
  return {
    path: "/m/inbox",
    activePane: "mailbox",
    scopes,
    selectionCount: 0,
    accountCount: 1,
    hasFocusedThread: false,
    isFirstAccountOnly: true,
  };
}

function runAction(id: string, shortcut: string, extra: Partial<Action> = {}) {
  const run = vi.fn<() => void>();
  const action = { id, label: id, group: "Navigate", shortcut, run, ...extra } as Action;
  return { action, run };
}

let registry: ActionRegistry;
let scopes: ActionScope[];
let suspended: boolean;
let pending: (string | null)[];
let deadEnds: string[];
let movedNotices: string[];
let uninstall: () => void;

function press(keyInit: KeyboardEventInit, target: Element = document.body): boolean {
  return fireEvent.keyDown(target, keyInit);
}

beforeEach(() => {
  vi.useFakeTimers();
  registry = new ActionRegistry();
  scopes = ["global"];
  suspended = false;
  pending = [];
  deadEnds = [];
  movedNotices = [];
  uninstall = installKeyDispatcher(window, {
    registry,
    context: () => ctxWith(scopes),
    onPendingChange: (prefix) => pending.push(prefix),
    onDeadEnd: (sequence) => deadEnds.push(sequence),
    onMoved: (action, key) => movedNotices.push(`${action.label} is now ${key}`),
    isSuspended: () => suspended,
    mac: false,
  });
});

afterEach(() => {
  uninstall();
  for (const scope of ALL_SCOPES) setController(scope, null);
  document.body.innerHTML = "";
  vi.useRealTimers();
});

describe("installKeyDispatcher", () => {
  test("a single key runs its action and claims the event", () => {
    const compose = runAction("compose", "c");
    registry.define(compose.action);

    const notCancelled = press({ key: "c" });

    expect(compose.run).toHaveBeenCalledTimes(1);
    expect(notCancelled).toBe(false);
  });

  test("g i waits for the second key, reports the prefix, then runs", () => {
    const inbox = runAction("inbox", "g i");
    registry.define(inbox.action);

    press({ key: "g" });
    expect(inbox.run).not.toHaveBeenCalled();
    expect(pending.at(-1)).toBe("g");

    press({ key: "i" });
    expect(inbox.run).toHaveBeenCalledTimes(1);
    expect(pending.at(-1)).toBeNull();
  });

  test("a key that is part of an IME composition is not a shortcut", () => {
    const compose = runAction("compose", "c");
    registry.define(compose.action);

    // WebKit reports the composition's edge keystrokes with isComposing
    // false and only keyCode 229 to tell them apart.
    expect(press({ key: "c", isComposing: false, keyCode: 229 })).toBe(true);
    expect(press({ key: "c", isComposing: true })).toBe(true);

    expect(compose.run).not.toHaveBeenCalled();
  });

  describe("text fields and overlays", () => {
    test("editing chords stay with the field even when bound", () => {
      const copy = runAction("copy-link", "Mod+c");
      registry.define(copy.action);
      const input = document.createElement("textarea");
      document.body.append(input);

      expect(press({ key: "c", ctrlKey: true }, input)).toBe(true);
      expect(copy.run).not.toHaveBeenCalled();
    });

    test("/ opens search from the page and types a slash in a text field", () => {
      const search = runAction("shell.search-palette", "/");
      registry.define(search.action);
      const input = document.createElement("input");
      const editor = document.createElement("div");
      editor.setAttribute("contenteditable", "true");
      document.body.append(input, editor);

      expect(press({ key: "/", code: "Slash" }, input)).toBe(true);
      expect(press({ key: "/", code: "Slash" }, editor)).toBe(true);
      expect(search.run).not.toHaveBeenCalled();

      expect(press({ key: "/", code: "Slash" })).toBe(false);
      expect(search.run).toHaveBeenCalledTimes(1);
    });

    test("an open dialog owns its keys", () => {
      const compose = runAction("compose", "c");
      registry.define(compose.action);
      document.body.innerHTML = `<div role="dialog" data-state="open"><button>Ok</button></div>`;

      press({ key: "c" }, document.querySelector("button")!);
      expect(compose.run).not.toHaveBeenCalled();
    });
  });

  test("Todos shortcuts do not consume ordinary text typed into fields", () => {
    registry.defineMany(todoActions.map(fromDefinition));
    const done = vi.fn<() => void>();
    setController("todo", { done });
    scopes = ["todo", "global"];
    const input = document.createElement("input");
    const editor = document.createElement("div");
    editor.setAttribute("contenteditable", "true");
    document.body.append(input, editor);

    expect(press({ key: " " }, input)).toBe(true);
    expect(press({ key: "e" }, input)).toBe(true);
    expect(press({ key: "g" }, editor)).toBe(true);
    expect(press({ key: "x" }, editor)).toBe(true);

    expect(done).not.toHaveBeenCalled();
    expect(pending.at(-1)).not.toBe("g");
  });

  test("a plain key on a button of a letter changes no mail; chords and Escape still run", () => {
    const archive = runAction("mail.archive", "e");
    const trash = runAction("mail.trash", "Backspace");
    const chord = runAction("shell.palette", "Mod+k");
    const back = runAction("mail.back", "Escape");
    for (const { action } of [archive, trash, chord, back]) registry.define(action);
    document.body.innerHTML = '<div data-compose-surface><button type="button">Send</button></div>';
    const send = document.querySelector("button")!;
    fireEvent.keyDown(send, { key: "e" });
    fireEvent.keyDown(send, { key: "Backspace" });
    expect(archive.run).not.toHaveBeenCalled();
    expect(trash.run).not.toHaveBeenCalled();
    fireEvent.keyDown(send, { key: "k", ctrlKey: true });
    fireEvent.keyDown(send, { key: "Escape" });
    expect(chord.run).toHaveBeenCalledTimes(1);
    expect(back.run).toHaveBeenCalledTimes(1);
  });

  test("isSuspended vetoes every key, modifier chords included", () => {
    const compose = runAction("compose", "c");
    const palette = runAction("palette", "Mod+k");
    registry.defineMany([compose.action, palette.action]);
    suspended = true;

    press({ key: "c" });
    press({ key: "k", ctrlKey: true });

    expect(compose.run).not.toHaveBeenCalled();
    expect(palette.run).not.toHaveBeenCalled();
  });

  test("a held key runs a state-changing action once, not once per repeat", () => {
    const archive = runAction("mail.archive", "e");
    const star = runAction("mail.star", "s");
    registry.defineMany([archive.action, star.action]);

    press({ key: "e" });
    for (let repeat = 0; repeat < 10; repeat += 1) {
      expect(press({ key: "e", repeat: true })).toBe(false);
    }
    press({ key: "s" });
    press({ key: "s", repeat: true });

    expect(archive.run).toHaveBeenCalledTimes(1);
    expect(star.run).toHaveBeenCalledTimes(1);
  });

  test("q closes a dialog as Esc does, but types in a field", () => {
    const dialog = document.createElement("div");
    dialog.setAttribute("role", "dialog");
    dialog.innerHTML = "<button>Keep</button><input />";
    document.body.append(dialog);
    const escapes: EventTarget[] = [];
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") escapes.push(event.target!);
    };
    document.addEventListener("keydown", onKey);
    try {
      const button = dialog.querySelector("button")!;
      expect(press({ key: "q" }, button)).toBe(false);
      expect(escapes).toEqual([button]);
      press({ key: "q" }, dialog.querySelector("input")!);
      expect(escapes).toEqual([button]);
    } finally {
      document.removeEventListener("keydown", onKey);
    }
  });
});

describe("single-key shortcuts off", () => {
  let off: boolean;

  beforeEach(() => {
    uninstall();
    off = true;
    uninstall = installKeyDispatcher(window, {
      registry,
      context: () => ctxWith(scopes),
      singleKeysOff: () => off,
      mac: false,
    });
  });

  test("a character does nothing and is left to the browser; chords and named keys still run", () => {
    const archive = runAction("archive", "e");
    const palette = runAction("palette", "Mod+k");
    const down = runAction("down", "ArrowDown");
    const goInbox = runAction("go-inbox", "g i");
    registry.defineMany([archive.action, palette.action, down.action, goInbox.action]);

    expect(press({ key: "e" })).toBe(true);
    expect(press({ key: "g" })).toBe(true);
    press({ key: "i" });
    expect(archive.run).not.toHaveBeenCalled();
    expect(goInbox.run).not.toHaveBeenCalled();

    press({ key: "k", ctrlKey: true });
    press({ key: "ArrowDown" });
    expect(palette.run).toHaveBeenCalledTimes(1);
    expect(down.run).toHaveBeenCalledTimes(1);

    off = false;
    press({ key: "e" });
    expect(archive.run).toHaveBeenCalledTimes(1);
  });
});

describe("a reply asked for while the next email opens", () => {
  let arrival: "coming" | "here" | "another";
  let gaveUp: string[];
  let another: string[];
  let stopped: string[];
  let noEmail: string[];
  let reply: ReturnType<typeof runAction>;
  let archive: ReturnType<typeof runAction>;
  let loseLetter: (lost: LostLetter) => void;

  beforeEach(() => {
    uninstall();
    arrival = "coming";
    gaveUp = [];
    another = [];
    stopped = [];
    noEmail = [];
    reply = runAction("mail.reply", "r");
    archive = runAction("mail.archive", "e");
    registry.defineMany([reply.action, archive.action]);
    uninstall = installKeyDispatcher(window, {
      registry,
      context: () => ctxWith(scopes),
      isSuspended: () => suspended,
      mac: true,
      early: { ready: () => true, load: () => Promise.resolve(), isBound: () => true },
      opening: {
        startsALetter: (token) => token === "r" || token === "f",
        holds: (token) => arrival === "coming" && token === "r",
        email: () => "next",
        arrival: () => arrival,
        onGiveUp: (key) => gaveUp.push(key),
        onAnother: (key) => another.push(key),
        onStopped: (key) => stopped.push(key),
        onNoEmail: (key) => noEmail.push(key),
        startedNone: ({ id }) => id === "now.reply",
        onLetterLost: (heard) => {
          loseLetter = heard;
          return () => undefined;
        },
      },
    });
  });

  const type = (text: string) => [...text].forEach((key) => press({ key }));

  test("says so on a page with no email to answer, and drops the words", () => {
    type("fee");
    expect(noEmail).toEqual(["f"]);
    expect(archive.run).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1_100);
    type("e");
    expect(archive.run).toHaveBeenCalledOnce();
  });

  test("drops the words after a reply key that starts no letter", () => {
    const nothing = runAction("now.reply", "f");
    registry.define(nothing.action);
    type("fee");
    expect(nothing.run).toHaveBeenCalledOnce();
    expect(archive.run).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1_100);
    type("e");
    expect(archive.run).toHaveBeenCalledOnce();
  });

  test("the list keys still work after a refused reply key, at any speed", () => {
    const down = runAction("list.down", "j");
    const open = runAction("list.open", "o");
    registry.defineMany([down.action, open.action]);
    arrival = "here";
    type("fjjj");
    expect(down.run).toHaveBeenCalledTimes(3);
    type("o");
    expect(open.run).toHaveBeenCalledOnce();
    expect(archive.run).not.toHaveBeenCalled();
  });

  test("a sentence that opens an email on its way starts no letter", () => {
    const open = runAction("list.open", "o");
    registry.define(open.action);
    type("for me the first date is best");
    expect(open.run).toHaveBeenCalledOnce();
    vi.advanceTimersByTime(2_000);
    expect(noEmail).toEqual(["f"]);
    expect(reply.run).not.toHaveBeenCalled();
    expect(archive.run).not.toHaveBeenCalled();
  });

  test("a reply key after a move answers once no more letters come", () => {
    const down = runAction("list.down", "j");
    registry.define(down.action);
    type("f");
    arrival = "here";
    type("jr");
    expect(down.run).toHaveBeenCalledOnce();
    expect(reply.run).not.toHaveBeenCalled();
    vi.advanceTimersByTime(700);
    expect(reply.run).toHaveBeenCalledOnce();
  });

  test("a sentence after a refused reply key opens nothing and changes no mail", () => {
    const down = runAction("list.down", "j");
    const open = runAction("list.open", "o");
    registry.defineMany([down.action, open.action]);
    type("fsee the good book");
    expect(open.run).not.toHaveBeenCalled();
    expect(archive.run).not.toHaveBeenCalled();
    type("jj");
    expect(down.run).toHaveBeenCalledOnce();
  });

  test("the rest of a sentence is dropped when the page gives up on a letter", () => {
    const down = runAction("list.down", "j");
    registry.define(down.action);
    loseLetter({});
    type("jee");
    expect(down.run).not.toHaveBeenCalled();
    expect(archive.run).not.toHaveBeenCalled();
  });

  test("a reply refused because its send still waits lets Undo work at once", () => {
    const undo = runAction("mail.undo", "u");
    const chord = runAction("mail.undo-chord", "Mod+z");
    registry.defineMany([undo.action, chord.action]);
    loseLetter({ typed: false, mayUndo: true });
    type("u");
    expect(undo.run).toHaveBeenCalledOnce();
    type("sue");
    expect(undo.run).toHaveBeenCalledOnce();
    expect(archive.run).not.toHaveBeenCalled();
    press({ key: "z", code: "KeyZ", metaKey: true });
    expect(chord.run).toHaveBeenCalledOnce();
  });

  test("words on their way to a refused reply undo nothing", () => {
    const undo = runAction("mail.undo", "u");
    registry.define(undo.action);
    loseLetter({ typed: true, mayUndo: true });
    type("u");
    loseLetter({ typed: false });
    type("u");
    expect(undo.run).not.toHaveBeenCalled();
  });

  test("waits for the email, and the words after it go to the letter", () => {
    type("reed");
    expect(reply.run).not.toHaveBeenCalled();
    expect(wordsInLetter()).toBe("eed");
    expect(reply.run).toHaveBeenCalledOnce();
    expect(archive.run).not.toHaveBeenCalled();
  });

  test("drops the words when no letter takes them", () => {
    type("ree");
    arrival = "here";
    vi.advanceTimersByTime(20);
    expect(reply.run).toHaveBeenCalledOnce();
    expect(archive.run).not.toHaveBeenCalled();
  });

  test("says so when the email takes too long", () => {
    type("re");
    vi.advanceTimersByTime(5100);
    expect(gaveUp).toEqual(["r"]);
    arrival = "here";
    vi.advanceTimersByTime(100);
    expect(reply.run).not.toHaveBeenCalled();
    expect(archive.run).not.toHaveBeenCalled();
  });

  test("starts no letter on a different email, and drops the words", () => {
    type("ree");
    arrival = "another";
    vi.advanceTimersByTime(20);
    expect(another).toEqual(["r"]);
    expect(reply.run).not.toHaveBeenCalled();
    expect(archive.run).not.toHaveBeenCalled();
  });

  const wordsInLetter = () => {
    const words: string[] = [];
    const letter = (event: KeyboardEvent) => {
      if (reply.run.mock.calls.length === 0) return;
      event.stopImmediatePropagation();
      words.push(event.key);
    };
    window.addEventListener("keydown", letter, true);
    arrival = "here";
    vi.advanceTimersByTime(20);
    window.removeEventListener("keydown", letter, true);
    return words.join("");
  };

  test.each([
    ["a word", { key: "Backspace", altKey: true }, "one two", "one three"],
    ["a word and the space after it", { key: "Backspace", altKey: true }, "one two ", "one three"],
    ["the line", { key: "Backspace", metaKey: true }, "one two", "three"],
  ])("deletes %s from the kept words", (_what, chord, before, after) => {
    type(`r${before}`);
    press(chord);
    type("three");
    expect(wordsInLetter()).toBe(after);
    expect(stopped).toEqual([]);
  });

  test("Escape ends it, and the next key is a command again", () => {
    type("re");
    press({ key: "Escape" });
    arrival = "here";
    vi.advanceTimersByTime(100);
    expect(reply.run).not.toHaveBeenCalled();
    expect(stopped).toEqual([]);
    type("e");
    expect(archive.run).toHaveBeenCalledOnce();
  });

  test.each([
    ["paste", () => press({ key: "v", metaKey: true })],
    ["Tab", () => press({ key: "Tab" })],
    ["a click", () => window.dispatchEvent(new Event("pointerdown"))],
  ])("%s ends it with a message, and the words after it change no mail", (_what, act) => {
    type("re");
    act();
    type("ere");
    arrival = "here";
    vi.advanceTimersByTime(100);
    expect(stopped).toEqual(["r"]);
    expect(reply.run).not.toHaveBeenCalled();
    expect(archive.run).not.toHaveBeenCalled();
  });
});
