/* @vitest-environment jsdom */

import { act, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { ActionKey } from "@/components/ActionKey";
import { mailEntries } from "@/components/navMap";
import { railNavEntries } from "@/components/sidebarRail";
import { modeForKey } from "@/features/arrivals/types";
import type { Rail } from "@/features/modes/rail";
import { assistantShortcut } from "@/features/assistant/actions";
import { composeCommandOf } from "@/features/compose/session/composeShortcuts";
import { newSenderNote } from "@/features/modes/NewSenderChips";
import { useKeymapStore } from "@/state/keymapStore";

import { reregisterCatalog } from "./catalog";
import { setServedKeys } from "./definition";
import { applyServedKeymap } from "./servedKeymap";

function remap(keys: Record<string, string[]>) {
  act(() => {
    applyServedKeymap({
      actions: Object.entries(keys).map(([id, chords]) => ({ id, keys: chords })),
      remapped: Object.keys(keys),
    });
  });
}

afterEach(() => {
  setServedKeys(null);
  reregisterCatalog();
  useKeymapStore.setState({ singleKeys: true, remapped: [], problems: [] });
});

describe("a remap made while the app is open", () => {
  it("changes a key already on screen", () => {
    render(<ActionKey id="mail.archive" />);
    expect(screen.getByText("e")).toBeInTheDocument();
    remap({ "mail.archive": ["%"] });
    expect(screen.getByText("%")).toBeInTheDocument();
  });

  it("changes the keys the sidebar shows", () => {
    remap({ "nav.now": ["g ="], "nav.starred": ["g *"] });
    expect(railNavEntries(undefined).find((entry) => entry.key === "now")?.shortcut).toBe("g =");
    expect(mailEntries().find((entry) => entry.key === "starred")?.shortcut).toBe("g *");
    const fromDaemon = { entries: [{ id: "now", name: "Now", key: "g h", group: "home" }] };
    expect(railNavEntries(fromDaemon as unknown as Rail)[0]?.shortcut).toBe("g =");
  });

  it("changes the keys that pick and answer in the move dialog", () => {
    remap({ "move-picker.messages": ["j"], "modes.move": ["W"] });
    expect(modeForKey("j")).toBe("messages");
    expect(modeForKey("m")).toBeUndefined();
    expect(newSenderNote()).toMatch(/^New sender: W then /);
  });

  it("changes the assistant and compose chords", () => {
    remap({ "assistant.toggle": ["Mod+j"], "compose.save": ["Mod+Shift+y"] });
    expect(assistantShortcut()).toBe("Mod+j");
    const save = { key: "y", metaKey: false, ctrlKey: true, shiftKey: true };
    expect(composeCommandOf(save)).toBe("handleSaveClick");
    expect(composeCommandOf({ ...save, key: "s", shiftKey: false })).toBeNull();
  });

  it("leaves a key the person unbound off screen, without breaking anything", () => {
    remap({
      "nav.now": [],
      "nav.starred": [],
      "modes.move": [],
      "assistant.toggle": [],
      "compose.save": ["x"],
    });
    expect(
      railNavEntries(undefined).find((entry) => entry.key === "now")?.shortcut,
    ).toBeUndefined();
    expect(mailEntries().find((entry) => entry.key === "starred")?.shortcut).toBeUndefined();
    expect(newSenderNote()).toBeNull();
    expect(assistantShortcut()).toBeUndefined();
    const save = { key: "s", metaKey: false, ctrlKey: true, shiftKey: false };
    expect(composeCommandOf(save)).toBeNull();
    expect(composeCommandOf({ ...save, key: "Enter" })).toBe("requestSend");
  });
});
