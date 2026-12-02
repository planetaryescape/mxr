/* @vitest-environment jsdom */

import { act, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { ActionKey } from "@/components/ActionKey";
import { Page } from "@/components/Page";
import { mailEntries } from "@/components/navMap";
import { railNavEntries } from "@/components/sidebarRail";
import { newSenderChoice } from "@/features/arrivals/MoveToModeDialog";
import { modeForKey, moveKeys } from "@/features/arrivals/types";
import type { Rail } from "@/features/modes/rail";
import { assistantShortcut } from "@/features/assistant/actions";
import { composeCommandOf } from "@/features/compose/session/composeShortcuts";
import { newSenderNote } from "@/features/modes/NewSenderChips";
import { kindOptionForKey } from "@/features/places/placeCopy";
import { snoozedEmptyBody } from "@/features/snoozed/SnoozedRoute";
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

  it("answers and picks with a remapped key in the case it was bound", () => {
    expect(newSenderChoice("m", false)).toBeNull();
    expect(newSenderChoice("m", true)).toBe("people");
    remap({ "new-sender-picker.people": ["p"], "sender-kind-picker.people": ["P"] });
    expect(newSenderChoice("p", false)).toBe("people");
    expect(kindOptionForKey("p")?.kind).toBe("people");
    remap({ "sender-kind-picker.people": ["P"], "sender-kind-picker.reading": ["p"] });
    expect(kindOptionForKey("p")?.kind).toBe("reading");
    expect(kindOptionForKey("P")?.kind).toBe("people");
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

  it("keeps every other move choice when two move keys are unbound", () => {
    remap({ "move-picker.todo": [], "move-picker.updates": [], "move-picker.archive": ["g a"] });
    expect(moveKeys().map(([, mode]) => mode)).toEqual([
      "messages",
      "todo",
      "updates",
      "reading",
      "archive",
    ]);
    expect(modeForKey("")).toBeUndefined();
    expect(modeForKey("r")).toBe("reading");
    expect(moveKeys().find(([, mode]) => mode === "archive")?.[0]).toBe("");
  });

  it("shows a page and its copy when their keys are unbound", () => {
    remap({ "page.controls": [], "mail.snooze": [] });
    render(
      <Page title="Snoozed" toolbar={<span>filters</span>}>
        <p>{snoozedEmptyBody()}</p>
      </Page>,
    );
    expect(screen.getByRole("heading", { name: "Snoozed" })).toBeInTheDocument();
    expect(screen.getByText("filters")).toBeInTheDocument();
    expect(
      screen.getByText("Snooze a conversation to send it away until later."),
    ).toBeInTheDocument();
  });
});
