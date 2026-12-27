const LETTER = "[data-compose-surface]";
const LETTER_WINDOW = `[role="dialog"][data-state="open"] ${LETTER}`;
const LETTER_TEXT = '.cm-content[contenteditable="true"], .ProseMirror[contenteditable="true"]';
const FIELD = 'input:enabled, textarea:enabled, [contenteditable="true"]';
const BOX = '[role="dialog"], [role="alertdialog"], [role="menu"]';
const OPEN_BOX =
  '[role="dialog"][data-state="open"], [role="alertdialog"][data-state="open"], [role="menu"][data-state="open"]';
const CLOSING_BOX =
  '[role="dialog"][data-state="closed"], [role="alertdialog"][data-state="closed"], [role="menu"][data-state="closed"]';
const BESIDE_LETTER = `${LETTER}, ${BOX}, [data-radix-popper-content-wrapper], [data-sonner-toaster], .app-shell-rightrail, aside[aria-label="Assistant"]`;

export const TAKE_CURSOR = "mxr-take-cursor";

let letter: Element | null = null;
let field: HTMLElement | null = null;
let pressed = false;

export function leaveLetter(): void {
  letter = null;
  field = null;
}

function enterLetter(surface: Element): void {
  if (surface !== letter) field = null;
  letter = surface;
}

function letterInUse(): Element | null {
  return document.querySelector(LETTER_WINDOW) ?? (letter?.isConnected ? letter : null);
}

function boxIsOpenOver(surface: Element): boolean {
  return [...document.querySelectorAll(OPEN_BOX)].some((box) => !box.contains(surface));
}

export function letterField(): HTMLElement | null {
  const surface = letterInUse();
  const text = surface?.querySelector<HTMLElement>(LETTER_TEXT);
  if (!surface || !text || boxIsOpenOver(surface)) return null;
  return field && surface.contains(field) && field.matches(FIELD) ? field : text;
}

export function strayedFromLetter(target: EventTarget | null): HTMLElement | null {
  if (!(target instanceof Element)) return null;
  const surface = letterInUse();
  if (!surface) return null;
  const closing = target.closest(CLOSING_BOX);
  const strayed = closing ? !closing.contains(surface) : target.contains(surface);
  return strayed ? letterField() : null;
}

export function letterIsChanging(target: EventTarget | null): boolean {
  const surface = letterInUse();
  if (!surface?.querySelector("[inert]")) return false;
  return target instanceof Element && target.contains(surface);
}

export function cursorIsInText(): boolean {
  return document.activeElement?.matches(FIELD) ?? false;
}

export function wordsOnAButton(event: KeyboardEvent): HTMLElement | null {
  if (event.key.length !== 1 || event.key === " ") return null;
  if (event.metaKey || event.ctrlKey || event.altKey) return null;
  if (!field || !(event.target instanceof Element) || event.target.closest(FIELD)) return null;
  return event.target.closest(LETTER) === letter ? letterField() : null;
}

export function takeCursor(text: HTMLElement): void {
  if (text.dispatchEvent(new Event(TAKE_CURSOR, { cancelable: true })))
    text.focus({ preventScroll: true });
}

export function returnToLetter(): boolean {
  const back = letterField();
  if (back) takeCursor(back);
  return back !== null;
}

export function returnWhenLost(): void {
  const active = document.activeElement;
  if (!active || !field || !letter?.isConnected) return;
  if (active.contains(letter) || active.matches(":disabled")) returnToLetter();
}

export function typesOutsideLetter(): boolean {
  const active = document.activeElement;
  return Boolean(active?.matches(FIELD) && !active.closest(`${LETTER}, ${CLOSING_BOX}`));
}

export function followLetterFocus(target: Window): () => void {
  const onFocusIn = (event: FocusEvent) => {
    if (!(event.target instanceof HTMLElement)) return;
    const surface = event.target.closest(LETTER);
    if (surface) {
      enterLetter(surface);
      if (event.target.matches(FIELD)) field = event.target;
      return;
    }
    if (pressed && event.target.contains(letter)) return;
    if (!event.target.closest(BESIDE_LETTER)) leaveLetter();
  };
  const onPointerDown = (event: PointerEvent) => {
    if (!(event.target instanceof Element)) return;
    const surface = event.target.closest(LETTER);
    pressed = surface !== null;
    if (surface) enterLetter(surface);
    else if (!event.target.closest(BESIDE_LETTER) && !document.querySelector(BOX)) leaveLetter();
  };
  const onPointerUp = () => {
    pressed = false;
  };
  target.addEventListener("focusin", onFocusIn, true);
  target.addEventListener("pointerdown", onPointerDown, true);
  target.addEventListener("pointerup", onPointerUp, true);
  return () => {
    target.removeEventListener("focusin", onFocusIn, true);
    target.removeEventListener("pointerdown", onPointerDown, true);
    target.removeEventListener("pointerup", onPointerUp, true);
    leaveLetter();
  };
}
