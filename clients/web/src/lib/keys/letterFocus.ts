const LETTER = "[data-compose-surface]:not([data-closing])";
const LETTER_WINDOW = `[role="dialog"][data-state="open"] ${LETTER}`;
const LETTER_TEXT = '.cm-content[contenteditable="true"], .ProseMirror[contenteditable="true"]';
const EMPTY_TO = 'input[placeholder="To…"]:enabled';
const FIELD = 'input:enabled, textarea:enabled, [contenteditable="true"]';
const BOX = '[role="dialog"], [role="alertdialog"], [role="menu"]';
const OPEN_BOX =
  '[role="dialog"][data-state="open"], [role="alertdialog"][data-state="open"], [role="menu"][data-state="open"]';
const CLOSING_BOX =
  '[role="dialog"][data-state="closed"], [role="alertdialog"][data-state="closed"], [role="menu"][data-state="closed"]';
const TOASTS = "[data-sonner-toaster]";
const AROUND_THE_PAGE = ".app-shell-topbar, .app-shell-sidebar, .app-shell-statusbar";
const ASSISTANT = 'aside[aria-label="Assistant"]';
const ASSISTANT_TEXT = 'textarea[aria-label="Message the assistant"]';
const BESIDE_LETTER = `${LETTER}, ${BOX}, [data-radix-popper-content-wrapper], ${TOASTS}, ${AROUND_THE_PAGE}, .app-shell-rightrail, ${ASSISTANT}`;

export const TAKE_CURSOR = "mxr-take-cursor";

let letter: Element | null = null;
let field: HTMLElement | null = null;
let control: Element | null = null;
let pressed: Element | null = null;
let buttonTookCursor = false;
let beforeToast: HTMLElement | null = null;

export function leaveLetter(): void {
  beforeToast = null;
  letter = null;
  field = null;
  control = null;
  buttonTookCursor = false;
}

function enterLetter(surface: Element): void {
  if (surface !== letter) field = null;
  letter = surface;
}

function letterInUse(): Element | null {
  const active = document.querySelector(LETTER_WINDOW);
  if (active) return active;
  return letter?.isConnected && !letter.hasAttribute("data-closing") ? letter : null;
}

function boxIsOpenOver(surface: Element): boolean {
  return [...document.querySelectorAll(OPEN_BOX)].some(
    (box) => !box.contains(surface) && !box.hasAttribute("data-passive-popover"),
  );
}

export function letterField(): HTMLElement | null {
  const surface = letterInUse();
  const text = surface?.querySelector<HTMLElement>(LETTER_TEXT);
  if (!surface || !text || boxIsOpenOver(surface)) return null;
  if (field && surface.contains(field) && field.matches(FIELD)) return field;
  return surface.querySelector<HTMLElement>(EMPTY_TO) ?? text;
}

export function onWordsOfAToast(target: Element): boolean {
  return target.closest(TOASTS) !== null && !target.closest("button, a");
}

function selectsText(): boolean {
  return document.getSelection()?.isCollapsed === false;
}

function selectsTextOutside(surface: Element): boolean {
  const start = document.getSelection()?.anchorNode ?? null;
  return selectsText() && !surface.querySelector(LETTER_TEXT)?.contains(start);
}

function fieldBeforeToast(target: Element): HTMLElement | null {
  if (!beforeToast?.isConnected) return null;
  return target === document.body || onWordsOfAToast(target) ? beforeToast : null;
}

export function strayedFromLetter(event: KeyboardEvent): HTMLElement | null {
  const { target } = event;
  if (!(target instanceof Element)) return null;
  const outside = fieldBeforeToast(target);
  if (outside) return (event.metaKey || event.ctrlKey) && selectsText() ? null : outside;
  const surface = letterInUse();
  if (!surface) return null;
  if ((event.metaKey || event.ctrlKey) && selectsTextOutside(surface)) return null;
  const closing = target.closest(CLOSING_BOX);
  const strayed = closing
    ? !closing.contains(surface)
    : target.contains(surface) || onWordsOfAToast(target);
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

function assistantAround(target: Element): Element | null {
  if (target.closest("[data-keys-owner]") || target.matches(FIELD)) return null;
  const menu = target.closest(CLOSING_BOX)?.getAttribute("aria-labelledby");
  const place = menu ? document.getElementById(menu) : target;
  return place?.closest(ASSISTANT) ?? null;
}

export function onAButtonOfAWriter(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  return target.closest(LETTER) !== null || assistantAround(target) !== null;
}

export function wordsOnAButton(event: KeyboardEvent): HTMLElement | null {
  if (event.key.length !== 1 || event.key === " ") return null;
  if (event.metaKey || event.ctrlKey || event.altKey) return null;
  const assistant = event.target instanceof Element ? assistantAround(event.target) : null;
  if (assistant) return assistant.querySelector<HTMLElement>(ASSISTANT_TEXT);
  if (!field || !(event.target instanceof Element) || event.target.closest(FIELD)) return null;
  const onLetter = event.target.closest(LETTER) === letter;
  if (!onLetter && !event.target.closest(`${TOASTS}, ${AROUND_THE_PAGE}, [data-passive-popover]`))
    return null;
  const back = letterField();
  return back && event.target.closest('[role="toolbar"]')
    ? (letter?.querySelector<HTMLElement>(LETTER_TEXT) ?? null)
    : back;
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

function cursorIsLost(): boolean {
  const active = document.activeElement;
  if (!active || !field || !letter?.isConnected || selectsTextOutside(letter)) return false;
  return active.contains(letter) || active.matches(":disabled");
}

function controlIsGone(): boolean {
  return control !== null && (!control.isConnected || control.matches(":disabled"));
}

function whenFocusSettles(run: () => void): () => void {
  const settled = setTimeout(run);
  return () => clearTimeout(settled);
}

export function returnWhenControlGoes(): () => void {
  return whenFocusSettles(() => {
    if ((buttonTookCursor || controlIsGone()) && cursorIsLost()) returnToLetter();
  });
}

export function returnFromPanel(): () => void {
  return whenFocusSettles(() => {
    if (cursorIsLost()) returnToLetter();
  });
}

export function isFieldOutsideLetter(place: EventTarget | null): place is HTMLElement {
  if (!(place instanceof HTMLElement) || !place.isConnected) return false;
  return place.matches(FIELD) && !place.closest(`${LETTER}, ${CLOSING_BOX}`);
}

export function typesOutsideLetter(): boolean {
  return isFieldOutsideLetter(document.activeElement);
}

export function followLetterFocus(target: Window): () => void {
  const onFocusIn = (event: FocusEvent) => {
    if (!(event.target instanceof HTMLElement)) return;
    if (!event.target.closest(TOASTS)) beforeToast = null;
    const surface = event.target.closest(LETTER);
    if (surface) {
      enterLetter(surface);
      control = event.target;
      buttonTookCursor = false;
      if (event.target.matches(FIELD)) field = event.target;
      return;
    }
    if (pressed && event.target.contains(letter)) {
      buttonTookCursor = pressed.closest("button, a") !== null;
      return;
    }
    if (!event.target.closest(BESIDE_LETTER)) leaveLetter();
  };
  const onPointerDown = (event: PointerEvent) => {
    if (!(event.target instanceof Element)) return;
    const active = document.activeElement;
    if (!onWordsOfAToast(event.target)) beforeToast = null;
    else if (isFieldOutsideLetter(active)) beforeToast = active;
    const surface = event.target.closest(LETTER);
    pressed = surface && event.target;
    if (surface) enterLetter(surface);
    else if (!event.target.closest(BESIDE_LETTER) && !document.querySelector(BOX)) leaveLetter();
  };
  const onPointerUp = () => {
    pressed = null;
  };
  const onClick = (event: MouseEvent) => {
    if (!(event.target instanceof Element) || !onWordsOfAToast(event.target)) return;
    if (beforeToast?.isConnected) {
      if (!selectsText()) takeCursor(beforeToast);
      return;
    }
    const surface = letterInUse();
    if (surface && !selectsTextOutside(surface)) returnToLetter();
  };
  target.addEventListener("click", onClick, true);
  target.addEventListener("focusin", onFocusIn, true);
  target.addEventListener("pointerdown", onPointerDown, true);
  target.addEventListener("pointerup", onPointerUp, true);
  return () => {
    target.removeEventListener("click", onClick, true);
    target.removeEventListener("focusin", onFocusIn, true);
    target.removeEventListener("pointerdown", onPointerDown, true);
    target.removeEventListener("pointerup", onPointerUp, true);
    leaveLetter();
  };
}
