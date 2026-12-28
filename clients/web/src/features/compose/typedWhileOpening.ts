import { useEffect, useLayoutEffect } from "react";
import { toast } from "sonner";
import { create } from "zustand";

import { typesCharacter } from "@/lib/keys/chord";
import { isComposingKey } from "@/lib/keys/composition";
import { takeCursor } from "@/lib/keys/letterFocus";

import { useComposeUi } from "./composeUiStore";

export const EDITOR_MOUNT_WAIT_MS = 5000;
export const INSERT_TYPED = "mxr-insert-typed";

const EDITABLE = "input, textarea, select, [contenteditable='true']";
const SURFACE = "[data-compose-surface]";
const CLOSING_BOX = "[role='dialog'][data-state='closed']";
const OTHER_OWNERS =
  "[role='dialog'], [role='alertdialog'], [role='menu'], [data-radix-popper-content-wrapper]";
const TAB_FIELDS =
  'input:not([type="hidden"]):not([tabindex="-1"]):not(:disabled), textarea:not([tabindex="-1"]):not(:disabled), [contenteditable="true"]';

type Phase = "opening" | "opened" | "delivering" | "over" | "cancelled";

interface TypedWhileOpening {
  phase: Phase;
  typed: string;
  returning: boolean;
  start: (returning?: boolean) => void;
  opened: () => void;
  deliver: () => void;
  over: () => void;
  cancel: () => void;
  keep: (typed: string) => void;
}

export const useTypedWhileOpening = create<TypedWhileOpening>((set) => ({
  phase: "over",
  typed: "",
  returning: false,
  start: (returning = false) => set({ phase: "opening", typed: "", returning }),
  opened: () => set((state) => (state.phase === "opening" ? { phase: "opened" } : state)),
  deliver: () => set({ phase: "delivering" }),
  over: () => set({ phase: "over", returning: false }),
  cancel: () => set({ phase: "cancelled", typed: "", returning: false }),
  keep: (typed) => set({ typed }),
}));

export function takeWordsForReturn(): string {
  const { expected, loseExpected } = useComposeUi.getState();
  if (expected !== "returning") return "";
  const { typed } = useTypedWhileOpening.getState();
  loseExpected();
  return typed;
}

export function typeWhenOpen(words: string): boolean {
  if (useTypedWhileOpening.getState().phase !== "opening") return false;
  useTypedWhileOpening.setState({ typed: words, returning: true });
  return true;
}

let inserting = false;

function belongsElsewhere(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.closest(CLOSING_BOX) && !target.closest(SURFACE)) return false;
  if (target.isContentEditable || target.closest(`${EDITABLE}, ${SURFACE}`)) return true;
  const owner = target.closest(OTHER_OWNERS);
  return owner !== null && owner.querySelector(SURFACE) === null;
}

function composerField(target: EventTarget | null): HTMLElement | null {
  if (!(target instanceof HTMLElement) || !target.closest(SURFACE)) return null;
  return target.isContentEditable || target.matches("input, textarea") ? target : null;
}

function nextComposerField(field: HTMLElement): HTMLElement | null {
  const surface = field.closest(SURFACE);
  if (!surface) return null;
  const fields = [...surface.querySelectorAll<HTMLElement>(TAB_FIELDS)].filter(
    (candidate) => !candidate.closest("[hidden]") && candidate.offsetParent !== null,
  );
  const index = fields.indexOf(field);
  if (index === -1) return null;
  return fields[index + 1] ?? null;
}

function insertText(field: HTMLElement, text: string): HTMLElement {
  if (text === "\t" && field instanceof HTMLInputElement) {
    field.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Tab", bubbles: true, cancelable: true }),
    );
    const next = nextComposerField(field);
    if (next) {
      takeCursor(next);
      return next;
    }
    return field;
  }
  if (field instanceof HTMLInputElement && text === "\n") {
    field.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }),
    );
    return field;
  }
  if (field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement) {
    const end = field.value.length;
    field.setRangeText(text, field.selectionStart ?? end, field.selectionEnd ?? end, "end");
    field.dispatchEvent(new InputEvent("input", { bubbles: true }));
    return field;
  }
  const key = text === "\n" ? "Enter" : text === "\t" ? "Tab" : text;
  const free = field.dispatchEvent(
    new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }),
  );
  if (!free) return field;
  const typed = new CustomEvent<string>(INSERT_TYPED, { detail: text, cancelable: true });
  if (!field.dispatchEvent(typed)) return field;
  if (text === "\n") document.execCommand("insertParagraph");
  else document.execCommand("insertText", false, text);
  return field;
}

function deliverNext(field: HTMLElement): void {
  const { phase, typed, keep, over } = useTypedWhileOpening.getState();
  if (phase !== "delivering") return;
  const next = field.isContentEditable
    ? typed.slice(0, 1)
    : field instanceof HTMLInputElement
      ? (typed.match(/^(?:[\n\t]|[^\n\t]+)/)?.[0] ?? "")
      : typed;
  if (!next || !field.isConnected) {
    over();
    return;
  }
  keep(typed.slice(next.length));
  inserting = true;
  let targetField = field;
  try {
    targetField = insertText(field, next);
  } finally {
    inserting = false;
  }
  setTimeout(() => deliverNext(targetField), 0);
}

function keepKey(event: KeyboardEvent): void {
  const state = useTypedWhileOpening.getState();
  if (inserting || state.phase === "over" || state.phase === "cancelled" || isComposingKey(event))
    return;
  if (document.querySelector('[data-testid="unsaved-copy-choice"][data-choice-mode="conflict"]')) {
    state.cancel();
    return;
  }
  if (state.phase !== "delivering" && belongsElsewhere(event.target)) return;
  const typed = typesCharacter(event, undefined, event.getModifierState("AltGraph"));
  if (!typed && (event.metaKey || event.ctrlKey || event.altKey)) {
    if (state.returning) event.stopPropagation();
    return;
  }
  if (event.key === "Tab") {
    if (event.shiftKey || state.returning) return;
    if (state.phase === "opening" || state.phase === "delivering") {
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat) state.keep(`${state.typed}\t`);
    }
    return;
  }
  if (event.key === "Escape") {
    if (state.phase !== "opening" && !(state.returning && state.phase === "opened")) return;
    event.preventDefault();
    event.stopPropagation();
    const { returning } = state;
    const { expected, cancelExpected, closeCompose, loseExpected } = useComposeUi.getState();
    if (expected) {
      cancelExpected();
      return;
    }
    closeCompose();
    if (returning) loseExpected();
    return;
  }
  event.stopPropagation();
  if (event.repeat) {
    event.preventDefault();
    return;
  }
  if (typed) state.keep(state.typed + event.key);
  else if (event.key === "Enter") state.keep(`${state.typed}\n`);
  else if (event.key === "Backspace") state.keep(state.typed.slice(0, -1));
  else return;
  event.preventDefault();
}

function deliver(event: FocusEvent): void {
  const { phase, typed, deliver: begin, over, cancel } = useTypedWhileOpening.getState();
  const field = composerField(event.target);
  if (!field || phase === "delivering" || phase === "cancelled") return;
  if (document.querySelector('[data-testid="unsaved-copy-choice"][data-choice-mode="conflict"]')) {
    cancel();
    return;
  }
  if (!typed) {
    over();
    return;
  }
  begin();
  queueMicrotask(() => {
    takeCursor(field);
    deliverNext(field);
  });
}

function leave(event: PointerEvent): void {
  const target = event.target instanceof Element ? event.target : null;
  const { phase, returning, over } = useTypedWhileOpening.getState();
  useComposeUi.getState().cancelExpected();
  if (returning || phase === "delivering") return;
  if (!target?.closest(SURFACE)) over();
}

export function useKeepTypedWhileOpening(): void {
  const phase = useTypedWhileOpening((s) => s.phase);

  useLayoutEffect(() => {
    const unsubscribe = useComposeUi.subscribe((state, previous) => {
      if (state.expected) {
        if (state.expected !== previous.expected)
          useTypedWhileOpening.getState().start(state.expected === "returning");
        return;
      }
      const came = previous.expected !== null;
      const interruptedReturn = previous.expected === "returning" && state.openKind === "open";
      if (interruptedReturn) {
        const lost = useTypedWhileOpening.getState().typed;
        if (lost.trim()) {
          toast.warning("These words are not in the letter", {
            description: lost,
            duration: Infinity,
          });
        }
        if (state.intent && !state.intent.opensItself) useTypedWhileOpening.getState().start(false);
        else useTypedWhileOpening.setState({ phase: "over", typed: "", returning: false });
        return;
      }
      if (state.intent?.key === previous.intent?.key && !came) return;
      if (state.intent && !state.intent.opensItself) {
        if (!came) useTypedWhileOpening.getState().start();
      } else useTypedWhileOpening.setState({ phase: "over", typed: "", returning: false });
    });
    window.addEventListener("keydown", keepKey, true);
    window.addEventListener("pointerdown", leave, true);
    document.addEventListener("focusin", deliver, true);
    return () => {
      unsubscribe();
      window.removeEventListener("keydown", keepKey, true);
      window.removeEventListener("pointerdown", leave, true);
      document.removeEventListener("focusin", deliver, true);
    };
  }, []);

  useEffect(() => {
    if (phase !== "opened") return;
    const giveUp = setTimeout(() => useTypedWhileOpening.getState().over(), EDITOR_MOUNT_WAIT_MS);
    return () => clearTimeout(giveUp);
  }, [phase]);
}
