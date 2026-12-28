import type { KeyboardEvent } from "react";

import { definedKeys } from "@/lib/actions/definition";
import type { ActionBehavior } from "@/lib/actions/types";
import { formatChord, isMacPlatform } from "@/lib/keys/chord";
import { isComposingKey } from "@/lib/keys/overlayKeys";

export interface ComposeShortcutHandlers {
  busy: boolean;
  locked: boolean;
  openDraftHelp: () => void;
  canServerSave: boolean;
  revealCc: () => void;
  revealBcc: () => void;
  handleAttachShortcut: () => void;
  requestSendLater: () => void;
  openSignaturePicker: () => void;
  handleRefreshClick: () => Promise<void>;
  handleServerSaveClick: () => Promise<void>;
  openSnippetPicker: () => void;
  handleSaveClick: () => Promise<void>;
  requestSendAndArchive: () => void;
  requestSend: () => void;
  requestDiscard: () => void;
}

type Command = Exclude<keyof ComposeShortcutHandlers, "busy" | "locked" | "canServerSave">;

const COMPOSE_COMMANDS = {
  "compose.send": "requestSend",
  "compose.send-and-archive": "requestSendAndArchive",
  "compose.send-later": "requestSendLater",
  "compose.save": "handleSaveClick",
  "compose.save-to-server": "handleServerSaveClick",
  "compose.refresh": "handleRefreshClick",
  "compose.discard": "requestDiscard",
  "compose.add-cc": "revealCc",
  "compose.add-bcc": "revealBcc",
  "compose.attach": "handleAttachShortcut",
  "compose.signature": "openSignaturePicker",
  "compose.snippets": "openSnippetPicker",
  "compose.draft-for-me": "openDraftHelp",
} as const satisfies Record<string, Command>;

export const composeKeyActions: ActionBehavior[] = [
  ...Object.entries(COMPOSE_COMMANDS).map(([id, command]) => ({ id, command })),
  { id: "compose.fullscreen", command: "toggleFullscreen" },
];

function eventChords(id: string): string[] {
  return definedKeys(id).flatMap((chord) => {
    const match = /^Mod\+(Shift\+)?(.+)$/.exec(chord);
    return match?.[2] ? [`${match[1] ? "shift+" : ""}${match[2].toLowerCase()}`] : [];
  });
}

const composeChords = (): Readonly<Record<string, Command>> =>
  Object.fromEntries(
    Object.entries(COMPOSE_COMMANDS).flatMap(([id, command]) =>
      eventChords(id).map((chord) => [chord, command] as const),
    ),
  );

const WAITS_WHILE_BUSY = new Set<Command>([
  "handleRefreshClick",
  "handleServerSaveClick",
  "handleSaveClick",
]);

const WAITS_WHILE_LOCKED = new Set<Command>([
  "requestSendLater",
  "requestSendAndArchive",
  "requestSend",
  "requestDiscard",
]);

interface ChordEvent {
  target?: EventTarget | null;
  key: string;
  metaKey: boolean;
  ctrlKey: boolean;
  shiftKey: boolean;
}

export function composeCommandOf(event: ChordEvent): Command | null {
  const chord = chordOf(event);
  if (chord === null) return null;
  const chords = composeChords();
  const command = Object.hasOwn(chords, chord) ? (chords[chord] ?? null) : null;
  if (
    command === "requestDiscard" &&
    typeof Element !== "undefined" &&
    event.target instanceof Element &&
    event.target.closest("input, textarea, [contenteditable='true']")
  )
    return null;
  return command;
}

export function isComposeChord(event: ChordEvent): boolean {
  return composeCommandOf(event) !== null;
}

export function isComposeActionChord(event: ChordEvent, id: string): boolean {
  const chord = chordOf(event);
  return chord !== null && eventChords(id).includes(chord);
}

function chordOf(event: ChordEvent): string | null {
  if (!(event.metaKey || event.ctrlKey)) return null;
  return `${event.shiftKey ? "shift+" : ""}${event.key.toLowerCase()}`;
}

export function formatComposeShortcut(chord: string, mac = isMacPlatform()): string {
  const normalized = mac ? chord.replace(/^Mod\+Shift\+/, "Shift+Mod+") : chord;
  return formatChord(normalized, mac);
}

export function handleComposeShortcut(
  event: KeyboardEvent<HTMLDivElement>,
  handlers: ComposeShortcutHandlers,
) {
  if (event.defaultPrevented || isComposingKey(event)) return;
  const command = composeCommandOf(event);
  if (!command) return;
  event.preventDefault();
  event.stopPropagation();
  if (event.repeat) return;
  if (WAITS_WHILE_BUSY.has(command) && handlers.busy) return;
  if (WAITS_WHILE_LOCKED.has(command) && handlers.locked) return;
  if (command === "handleServerSaveClick" && !handlers.canServerSave) return;
  void handlers[command]();
}
