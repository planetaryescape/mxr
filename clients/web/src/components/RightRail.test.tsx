import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";

import { useModals } from "@/state/modalStore";
import { RightRail } from "./RightRail";

function showWindow({ covers }: { covers: boolean }) {
  vi.stubGlobal("matchMedia", (query: string) =>
    Object.assign(new EventTarget(), {
      matches: covers,
      media: query,
      onchange: null,
      addListener: () => undefined,
      removeListener: () => undefined,
    }),
  );
}

function openFromButton() {
  render(
    <>
      <button type="button">Opener</button>
      <aside>
        <RightRail />
      </aside>
    </>,
  );
  const opener = screen.getByRole("button", { name: "Opener" });
  opener.focus();
  act(() => useModals.getState().openRightRail("thread-context", null));
  return opener;
}

afterEach(() => {
  act(() => useModals.getState().closeRightRail());
  vi.unstubAllGlobals();
});

test("a panel over the page takes the focus, keeps Tab inside and gives the focus back", () => {
  showWindow({ covers: true });
  const opener = openFromButton();
  expect(screen.getByRole("heading", { name: "Context" })).toHaveFocus();

  const close = screen.getByRole("button", { name: /Close panel/ });
  close.focus();
  expect(fireEvent.keyDown(close, { key: "Tab" })).toBe(false);
  expect(close).toHaveFocus();

  act(() => useModals.getState().closeRightRail());
  expect(opener).toHaveFocus();
});

test("a panel beside the page leaves the focus and Tab alone", () => {
  showWindow({ covers: false });
  const opener = openFromButton();
  expect(opener).toHaveFocus();
  expect(
    fireEvent.keyDown(screen.getByRole("button", { name: /Close panel/ }), { key: "Tab" }),
  ).toBe(true);
});
