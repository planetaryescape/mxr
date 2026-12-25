import type { Action, ActionGroup } from "@/lib/actions/types";

export const EARLY_KEY_MS = 3000;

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
  isReplaying: () => boolean;
}

export function keepEarlyKeys(early: EarlyKeys): EarlyKeyKeeper {
  let kept: KeptKey[] = [];
  let replaying = false;
  let loading = false;

  const drop = () => {
    kept = [];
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

  return { keep, drop, isReplaying: () => replaying };
}
