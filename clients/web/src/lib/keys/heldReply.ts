import type { Action } from "@/lib/actions/types";

import { keyInit, pressAgain, type LostLetter } from "./earlyKeys";

export const HOLD_REPLY_MS = 5000;
const CHECK_MS = 16;

export type Arrival = "coming" | "here" | "another";

export interface OpeningEmail {
  startsALetter: (token: string) => boolean;
  holds: (token: string) => boolean;
  email: () => string | null;
  arrival: (email: string | null) => Arrival;
  onGiveUp: (key: string) => void;
  onAnother: (key: string) => void;
  onStopped: (key: string) => void;
  onNoEmail: (key: string) => void;
  startedNone: (action: Action) => boolean;
  onLetterLost: (heard: (lost: LostLetter) => void) => () => void;
}

export type Erase = "word" | "line";

export interface HeldReply {
  isHolding: () => boolean;
  isReplaying: () => "first" | "after" | null;
  hold: (event: KeyboardEvent) => void;
  erase: (what: Erase) => boolean;
  stop: () => void;
  drop: () => void;
}

function isText({ key = "", metaKey, ctrlKey }: KeyboardEventInit): boolean {
  return key === "Enter" || ([...key].length === 1 && !metaKey && !ctrlKey);
}

function erased(keys: readonly KeyboardEventInit[], what: Erase): KeyboardEventInit[] | null {
  const words: KeyboardEventInit[] = [];
  for (const init of keys) {
    if (init.key === "Backspace") words.pop();
    else if (isText(init)) words.push(init);
    else return null;
  }
  if (words.at(-1)?.key === "Enter") return words.slice(0, -1);
  const byWord = what === "word";
  const end = byWord ? words.findLastIndex(({ key }) => key !== " ") + 1 : words.length;
  const edge = words
    .slice(0, end)
    .findLastIndex(({ key }) => key === "Enter" || (byWord && key === " "));
  return words.slice(0, edge + 1);
}

export function holdReply(opening: OpeningEmail): HeldReply {
  const { email, arrival, onGiveUp, onAnother, onStopped } = opening;
  let held: KeyboardEventInit[] = [];
  let since = 0;
  let awaited: string | null = null;
  let timer: ReturnType<typeof setInterval> | undefined;
  let replaying: "first" | "after" | null = null;

  const drop = () => {
    clearInterval(timer);
    held = [];
  };

  const stop = () => {
    const key = held[0]?.key ?? "";
    drop();
    onStopped(key);
  };

  const erase = (what: Erase) => {
    const [opener, ...keys] = held;
    const left = opener ? erased(keys, what) : null;
    if (!opener || !left) return false;
    held = [opener, ...left];
    return true;
  };

  const replay = () => {
    clearInterval(timer);
    replaying = "first";
    try {
      while (held.length > 0) {
        const [next, ...rest] = held;
        held = rest;
        if (next) pressAgain(next);
        replaying = "after";
      }
    } finally {
      replaying = null;
    }
  };

  const check = () => {
    const state = arrival(awaited);
    if (state === "here") {
      replay();
      return;
    }
    const late = Date.now() - since > HOLD_REPLY_MS;
    if (state === "coming" && !late) return;
    const key = held[0]?.key ?? "";
    drop();
    if (state === "another") onAnother(key);
    else onGiveUp(key);
  };

  const hold = (event: KeyboardEvent) => {
    event.preventDefault();
    if (event.repeat) return;
    held = [...held, keyInit(event)];
    if (held.length > 1) return;
    since = Date.now();
    awaited = email();
    timer = setInterval(check, CHECK_MS);
  };

  return {
    hold,
    erase,
    stop,
    drop,
    isHolding: () => replaying === null && held.length > 0,
    isReplaying: () => replaying,
  };
}
