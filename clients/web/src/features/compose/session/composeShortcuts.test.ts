import type { KeyboardEvent } from "react";
import { describe, expect, it, vi } from "vitest";

import {
  composeCommandOf,
  formatComposeShortcut,
  handleComposeShortcut,
  type ComposeShortcutHandlers,
} from "./composeShortcuts";

function handlers(): ComposeShortcutHandlers {
  return {
    busy: false,
    locked: false,
    canServerSave: true,
    revealCc: vi.fn<() => void>(),
    revealBcc: vi.fn<() => void>(),
    handleAttachShortcut: vi.fn<() => void>(),
    requestSendLater: vi.fn<() => void>(),
    openSignaturePicker: vi.fn<() => void>(),
    openDraftHelp: vi.fn<() => void>(),
    handleRefreshClick: vi.fn<() => Promise<void>>(async () => {}),
    handleServerSaveClick: vi.fn<() => Promise<void>>(async () => {}),
    openSnippetPicker: vi.fn<() => void>(),
    handleSaveClick: vi.fn<() => Promise<void>>(async () => {}),
    requestSendAndArchive: vi.fn<() => void>(),
    requestSend: vi.fn<() => void>(),
    requestDiscard: vi.fn<() => void>(),
  };
}

function keyEvent(init: Partial<KeyboardEvent<HTMLDivElement>>) {
  const preventDefault = vi.fn<() => void>();
  const event = {
    defaultPrevented: false,
    metaKey: true,
    ctrlKey: false,
    shiftKey: false,
    repeat: false,
    key: "Enter",
    preventDefault,
    stopPropagation: vi.fn<() => void>(),
    ...init,
  } as unknown as KeyboardEvent<HTMLDivElement>;
  return { event, preventDefault };
}

describe("compose shortcuts", () => {
  it("a held ⌘↵ sends once and claims its repeats", () => {
    const bag = handlers();
    handleComposeShortcut(keyEvent({}).event, bag);
    const repeat = keyEvent({ repeat: true });
    handleComposeShortcut(repeat.event, bag);
    handleComposeShortcut(keyEvent({ repeat: true }).event, bag);
    expect(bag.requestSend).toHaveBeenCalledTimes(1);
    expect(repeat.preventDefault).toHaveBeenCalled();
  });

  it("a send key pressed during an upload reaches the send, which says why it waits", () => {
    const bag = { ...handlers(), busy: true };
    handleComposeShortcut(keyEvent({}).event, bag);
    handleComposeShortcut(keyEvent({ key: "s" }).event, bag);
    expect(bag.requestSend).toHaveBeenCalledOnce();
    expect(bag.handleSaveClick).not.toHaveBeenCalled();
    handleComposeShortcut(keyEvent({}).event, { ...bag, locked: true });
    expect(bag.requestSend).toHaveBeenCalledOnce();
  });

  it("⌘⇧⌫ is a discard chord everywhere, so its repeats are swallowed too", () => {
    expect(
      composeCommandOf({ key: "Backspace", shiftKey: true, metaKey: true, ctrlKey: false }),
    ).toBe("requestDiscard");
    const bag = handlers();
    const held = keyEvent({ key: "Backspace", shiftKey: true, repeat: true });
    handleComposeShortcut(held.event, bag);
    expect(held.preventDefault).toHaveBeenCalled();
    expect(bag.requestDiscard).not.toHaveBeenCalled();
  });

  it("formats compose shortcuts with macOS symbols on Mac and Ctrl labels elsewhere", () => {
    expect(formatComposeShortcut("Mod+Enter", true)).toBe("⌘↵");
    expect(formatComposeShortcut("Mod+Shift+l", true)).toBe("⇧⌘L");
    expect(formatComposeShortcut("Mod+Shift+Enter", true)).toBe("⇧⌘↵");
    expect(formatComposeShortcut("Mod+Shift+r", true)).toBe("⇧⌘R");
    expect(formatComposeShortcut("Mod+Shift+s", true)).toBe("⇧⌘S");
    expect(formatComposeShortcut("Mod+Shift+f", true)).toBe("⇧⌘F");

    expect(formatComposeShortcut("Mod+Enter", false)).toBe("Ctrl+Enter");
    expect(formatComposeShortcut("Mod+Shift+l", false)).toBe("Ctrl+Shift+L");
    expect(formatComposeShortcut("Mod+Shift+Enter", false)).toBe("Ctrl+Shift+Enter");
    expect(formatComposeShortcut("Mod+Shift+r", false)).toBe("Ctrl+Shift+R");
    expect(formatComposeShortcut("Mod+Shift+s", false)).toBe("Ctrl+Shift+S");
    expect(formatComposeShortcut("Mod+Shift+f", false)).toBe("Ctrl+Shift+F");
  });
});
