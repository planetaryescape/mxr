export interface ShortcutState {
  keys: string;
  label: string;
  isDefault: boolean;
  active: boolean;
  error?: string;
}

export interface StartAnswer {
  problem: string | null;
}

export interface DesktopApp {
  platform: string;
  version: string;
  reportsDownloads?: boolean;
  getShortcut: () => Promise<ShortcutState | null>;
  setShortcut: (keys: string | null) => Promise<ShortcutState | null>;
  refreshBadge: () => void;
  startMxr?: () => Promise<StartAnswer>;
}

declare global {
  interface Window {
    mxrDesktop?: DesktopApp;
  }
}

export function desktopApp(): DesktopApp | null {
  return window.mxrDesktop ?? null;
}

const MODIFIER_KEYS = new Set(["Control", "Alt", "Shift", "Meta", "CapsLock", "Fn"]);

export function keysFromEvent(
  event: Pick<KeyboardEvent, "key" | "code" | "ctrlKey" | "altKey" | "shiftKey" | "metaKey">,
): string | null {
  if (MODIFIER_KEYS.has(event.key) || !event.code) return null;
  return [
    event.ctrlKey ? "Control" : null,
    event.altKey ? "Alt" : null,
    event.shiftKey ? "Shift" : null,
    event.metaKey ? "Super" : null,
    event.code,
  ]
    .filter((part) => part !== null)
    .join("+");
}
