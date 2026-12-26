/* @vitest-environment jsdom */

import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { toast } from "sonner";

import { useLetterControls } from "@/state/letterControlsStore";

import { Toaster } from "./sonner";

beforeEach(() => {
  vi.stubGlobal("matchMedia", () => ({ matches: false, addEventListener: () => {} }));
});
afterEach(async () => {
  toast.dismiss();
  await waitFor(() => {
    if (document.querySelector("[data-sonner-toast]")) throw new Error("A toast is still open");
  });
  vi.unstubAllGlobals();
});

const list = () => document.querySelector<HTMLElement>("[data-sonner-toaster]")!;

test("a press on a toast button leaves the focus where the person was typing", async () => {
  const undo = vi.fn<() => void>();
  render(<Toaster />);
  toast("Archived", { action: { label: "Undo", onClick: undo } });
  const button = await screen.findByRole("button", { name: "Undo" });

  expect(fireEvent.mouseDown(button)).toBe(false);
  fireEvent.click(button);

  expect(undo).toHaveBeenCalledOnce();
});

test("a toast moves above Send when the window gets narrower", async () => {
  vi.stubGlobal("innerWidth", 1440);
  vi.stubGlobal("innerHeight", 900);
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  const controls = document.createElement("div");
  let left = 700;
  controls.getBoundingClientRect = () => new DOMRect(left, 800, 400, 50);
  act(() => useLetterControls.setState({ element: controls }));
  render(<Toaster />);
  act(() => void toast("Archived"));
  await screen.findByText("Archived");
  expect(list().style.getPropertyValue("--offset-bottom")).toContain("statusbar");

  left = 200;
  act(() => {
    vi.stubGlobal("innerWidth", 1140);
    window.dispatchEvent(new Event("resize"));
  });
  expect(list().style.getPropertyValue("--offset-bottom")).toBe("112px");
  act(() => useLetterControls.setState({ element: null }));
});
