import type { Action, ActionGroup } from "@/lib/actions/types";

export const EARLY_KEY_MS = 3000;
export const TYPING_PAUSE_MS = 1000;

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

export interface EarlyKeys {
  ready: () => boolean;
  load: () => Promise<void>;
  isBound: (token: string) => boolean;
}

interface KeptKey {
  init: KeyboardEventInit;
  at: number;
}

export interface EarlyKeyKeeper {
  keep: (event: KeyboardEvent, token: string) => void;
  drop: () => void;
  lose: () => void;
  isReplaying: () => boolean;
  followsLostKey: (event: KeyboardEvent) => boolean;
}

export function keepEarlyKeys(early: EarlyKeys): EarlyKeyKeeper {
  let kept: KeptKey[] = [];
  let replaying = false;
  let loading = false;

  let lostAt: number | null = null;

  const drop = () => {
    kept = [];
    lostAt = null;
  };

  const lose = () => {
    kept = [];
    lostAt = Date.now();
  };

  const followsLostKey = (event: KeyboardEvent) => {
    if (lostAt === null) return false;
    const typed = belongsToTyping(event);
    const sameBurst = Date.now() - lostAt < TYPING_PAUSE_MS;
    lostAt = sameBurst && (typed || event.metaKey || event.ctrlKey) ? Date.now() : null;
    return typed && lostAt !== null;
  };

  const replay = () => {
    replaying = true;
    try {
      while (kept.length > 0) {
        const [next, ...rest] = kept;
        kept = rest;
        if (!next || Date.now() - next.at > EARLY_KEY_MS) continue;
        (document.activeElement ?? document.body).dispatchEvent(
          new KeyboardEvent("keydown", { ...next.init, bubbles: true, cancelable: true }),
        );
      }
    } finally {
      replaying = false;
    }
  };

  const keep = (event: KeyboardEvent, token: string) => {
    const plain = !event.metaKey && !event.ctrlKey && !event.altKey;
    if (!early.isBound(token) && !(plain && kept.length > 0)) return;
    event.preventDefault();
    if (event.repeat) return;
    const { key, code, shiftKey, metaKey, ctrlKey, altKey } = event;
    kept = [...kept, { init: { key, code, shiftKey, metaKey, ctrlKey, altKey }, at: Date.now() }];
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
