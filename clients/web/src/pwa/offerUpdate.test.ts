import { fireEvent } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";

import { offerUpdate, watchFirstTouch } from "./offerUpdate";

const macApp = {
  platform: "macos",
  version: "1.0.0",
  getShortcut: async () => null,
  setShortcut: async () => null,
  refreshBadge: () => undefined,
};

afterEach(() => {
  delete window.mxrDesktop;
});

function fakeUpdate() {
  return { apply: vi.fn<() => void>(), ask: vi.fn<(apply: () => void) => void>() };
}

test("the Mac app takes an update by itself while nobody has used the page", () => {
  window.mxrDesktop = macApp;
  const { apply, ask } = fakeUpdate();
  offerUpdate(apply, watchFirstTouch(), ask);
  expect(apply).toHaveBeenCalledOnce();
  expect(ask).not.toHaveBeenCalled();
});

test.each(["keydown", "pointerdown", "wheel"])("the Mac app asks first after a %s", (type) => {
  window.mxrDesktop = macApp;
  const { apply, ask } = fakeUpdate();
  const touched = watchFirstTouch();
  fireEvent(document.body, new Event(type, { bubbles: true }));
  offerUpdate(apply, touched, ask);
  expect(apply).not.toHaveBeenCalled();
  expect(ask).toHaveBeenCalledExactlyOnceWith(apply);
});

test("a browser always asks, because an update reloads its other tabs too", () => {
  const { apply, ask } = fakeUpdate();
  offerUpdate(apply, watchFirstTouch(), ask);
  expect(apply).not.toHaveBeenCalled();
  expect(ask).toHaveBeenCalledExactlyOnceWith(apply);
});
