import type { Action, ActionGroup } from "@/lib/actions/types";

import { typesCharacter } from "./chord";

export const EARLY_KEY_MS = 3000;
export const TYPING_PAUSE_MS = 1000;
export const REPLY_PAUSE_MS = 600;

const TYPING_KEYS: ReadonlySet<string> = new Set([
  "Backspace",
  "Delete",
  "Enter",
  "ArrowLeft",
  "ArrowRight",
  "ArrowUp",
  "ArrowDown",
  "Home",
  "End",
  "PageUp",
  "PageDown",
]);

const LINE_KEYS: ReadonlySet<string> = new Set(["ArrowUp", "ArrowDown"]);

const TEXT_CHORDS: ReadonlySet<string> = new Set(["a", "c", "v", "x", "z"]);

function belongsToTyping({ key, metaKey, ctrlKey }: KeyboardEvent): boolean {
  if (TYPING_KEYS.has(key)) return true;
  if (metaKey || ctrlKey) return TEXT_CHORDS.has(key.toLowerCase());
  return key.length === 1;
}

const HARMLESS_GROUPS: ReadonlySet<ActionGroup> = new Set([
  "Navigate",
  "Search",
  "Move",
  "View",
  "Select",
  "Analytics",
  "Diagnostics",
  "Settings",
  "Rules",
]);

export function mayRunLate(action: Pick<Action, "id" | "group">): boolean {
  return (
    HARMLESS_GROUPS.has(action.group) ||
    action.id.startsWith("nav.") ||
    action.id === "shell.compose"
  );
}

export type ListKey = "moves" | "opens" | "replies" | "undoes";

export interface LostLetter {
  typed?: boolean;
  mayUndo?: boolean;
}

export interface EarlyKeys {
  ready: () => boolean;
  load: () => Promise<void>;
  isBound: (token: string) => boolean;
  onLostWords?: (words: string) => void;
}

export function keyInit(event: KeyboardEvent): KeyboardEventInit {
  const { key, code, shiftKey, metaKey, ctrlKey, altKey } = event;
  return { key, code, shiftKey, metaKey, ctrlKey, altKey };
}

export function pressAgain(init: KeyboardEventInit): void {
  (document.activeElement ?? document.body).dispatchEvent(
    new KeyboardEvent("keydown", { ...init, bubbles: true, cancelable: true }),
  );
}

interface KeptKey {
  init: KeyboardEventInit;
  at: number;
}

export interface EarlyKeyKeeper {
  keep: (event: KeyboardEvent, token: string) => void;
  drop: () => void;
  lose: (lost?: LostLetter) => void;
  isReplaying: () => boolean;
  followsLostKey: (event: KeyboardEvent, listKey: () => ListKey | null) => boolean;
}

export function keepEarlyKeys(early: EarlyKeys): EarlyKeyKeeper {
  let kept: KeptKey[] = [];
  let replaying = false;
  let loading = false;

  let lostAt: number | null = null;
  let words = false;
  let undoable = false;
  let lastKey = "";
  let replyLater: ReturnType<typeof setTimeout> | undefined;
  let lostText = "";
  let lostFlush: ReturnType<typeof setTimeout> | undefined;

  const flushLostText = () => {
    clearTimeout(lostFlush);
    lostFlush = undefined;
    const text = lostText;
    lostText = "";
    if (text.trim()) early.onLostWords?.(text);
  };

  const drop = () => {
    clearTimeout(replyLater);
    flushLostText();
    kept = [];
    lostAt = null;
  };

  const lose = ({ typed = true, mayUndo = false }: LostLetter = {}) => {
    clearTimeout(replyLater);
    flushLostText();
    kept = [];
    lostAt = Date.now();
    words = typed;
    undoable = mayUndo;
    lastKey = "";
  };

  const followsLostKey = (event: KeyboardEvent, listKey: () => ListKey | null) => {
    clearTimeout(replyLater);
    if (lostAt === null) return false;
    const typed = belongsToTyping(event);
    const sameBurst = Date.now() - lostAt < TYPING_PAUSE_MS;
    lostAt = sameBurst && (typed || event.metaKey || event.ctrlKey) ? Date.now() : null;
    if (lostAt === null) {
      flushLostText();
      return false;
    }
    const again = event.key === lastKey;
    lastKey = event.key;
    if (!typed) return false;
    const kind = listKey();
    if (kind === "undoes") {
      const undoes = undoable && (!words || event.metaKey || event.ctrlKey);
      words ||= !undoes;
      return !undoes;
    }
    if (kind === "replies" && !words) {
      const init = keyInit(event);
      replyLater = setTimeout(() => {
        lostAt = null;
        pressAgain(init);
      }, REPLY_PAUSE_MS);
      return true;
    }
    if (LINE_KEYS.has(event.key) || (kind && !words) || (kind === "moves" && again)) return false;
    words = true;
    if (early.onLostWords) {
      const printable = typesCharacter(event, undefined, event.getModifierState("AltGraph"));
      if (printable) lostText += event.key;
      else if (event.key === "Enter") lostText += "\n";
      else if (event.key === "Backspace") lostText = lostText.slice(0, -1);
      clearTimeout(lostFlush);
      lostFlush = setTimeout(flushLostText, TYPING_PAUSE_MS);
    }
    return true;
  };

  const replay = () => {
    replaying = true;
    try {
      while (kept.length > 0) {
        const [next, ...rest] = kept;
        kept = rest;
        if (!next || Date.now() - next.at > EARLY_KEY_MS) continue;
        pressAgain(next.init);
      }
    } finally {
      replaying = false;
    }
  };

  const keep = (event: KeyboardEvent, token: string) => {
    const plain = !event.metaKey && !event.ctrlKey && !event.altKey;
    if (!early.isBound(token) && !((plain || typesCharacter(event)) && kept.length > 0)) return;
    event.preventDefault();
    if (event.repeat) return;
    kept = [...kept, { init: keyInit(event), at: Date.now() }];
    if (loading) return;
    loading = true;
    early
      .load()
      .then(replay, drop)
      .finally(() => {
        loading = false;
      });
  };

  return { keep, drop, lose, isReplaying: () => replaying, followsLostKey };
}
