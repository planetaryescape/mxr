import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";

import { keysFromEvent, type DesktopApp, type ShortcutState } from "./desktopApp";
import { NewMessageShortcutRow } from "./NewMessageShortcutRow";

const standard: ShortcutState = {
  keys: "control+alt+super+KeyM",
  label: "⌃⌥⌘M",
  isDefault: true,
  active: true,
};

function show(setShortcut: DesktopApp["setShortcut"]) {
  window.mxrDesktop = {
    platform: "macos",
    version: "1",
    getShortcut: async () => standard,
    setShortcut,
    refreshBadge: () => undefined,
  };
  render(
    <QueryClientProvider client={new QueryClient()}>
      <NewMessageShortcutRow />
    </QueryClientProvider>,
  );
}

afterEach(() => {
  delete window.mxrDesktop;
});

test("the keys you press become the shortcut, and the default can come back", async () => {
  const setShortcut = vi.fn<DesktopApp["setShortcut"]>(async (keys) =>
    keys ? { ...standard, keys, label: "⌥⌘M", isDefault: false } : standard,
  );
  show(setShortcut);
  fireEvent.click(await screen.findByRole("button", { name: "Change" }));
  const listener = screen.getByRole("button", { name: "Press the new keys, or Esc" });
  fireEvent.keyDown(listener, { key: "Meta", code: "MetaLeft", metaKey: true });
  expect(setShortcut).not.toHaveBeenCalled();
  fireEvent.keyDown(listener, { key: "µ", code: "KeyM", altKey: true, metaKey: true });
  expect(await screen.findByText("⌥⌘M")).toBeVisible();
  expect(setShortcut).toHaveBeenCalledWith("Alt+Super+KeyM");

  fireEvent.click(screen.getByRole("button", { name: "Use the default" }));
  expect(await screen.findByText("⌃⌥⌘M")).toBeVisible();
  expect(setShortcut).toHaveBeenLastCalledWith(null);
});

test("Esc keeps the shortcut, and a refused one says why", async () => {
  const setShortcut = vi.fn<DesktopApp["setShortcut"]>(async () => ({
    ...standard,
    error: "⌥⌘M is taken by another app. Try a different one.",
  }));
  show(setShortcut);
  fireEvent.click(await screen.findByRole("button", { name: "Change" }));
  fireEvent.keyDown(screen.getByRole("button", { name: /Press the new keys/ }), {
    key: "Escape",
    code: "Escape",
  });
  expect(setShortcut).not.toHaveBeenCalled();

  fireEvent.click(screen.getByRole("button", { name: "Change" }));
  fireEvent.keyDown(screen.getByRole("button", { name: /Press the new keys/ }), {
    key: "m",
    code: "KeyM",
    altKey: true,
    metaKey: true,
  });
  expect(await screen.findByRole("alert")).toHaveTextContent("taken by another app");
});

test("a modifier alone is not a shortcut", () => {
  const event = { ctrlKey: true, altKey: false, shiftKey: true, metaKey: false };
  expect(keysFromEvent({ ...event, key: "Shift", code: "ShiftLeft" })).toBeNull();
  expect(keysFromEvent({ ...event, key: "J", code: "KeyJ" })).toBe("Control+Shift+KeyJ");
});
