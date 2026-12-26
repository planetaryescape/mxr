/* @vitest-environment jsdom */

import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { toast } from "sonner";

import { Toaster } from "./sonner";

beforeEach(() => {
  vi.stubGlobal("matchMedia", () => ({ matches: false, addEventListener: () => {} }));
});
afterEach(() => {
  toast.dismiss();
  vi.unstubAllGlobals();
});

test("a press on a toast button leaves the focus where the person was typing", async () => {
  const undo = vi.fn<() => void>();
  render(<Toaster />);
  toast("Archived", { action: { label: "Undo", onClick: undo } });
  const button = await screen.findByRole("button", { name: "Undo" });

  expect(fireEvent.mouseDown(button)).toBe(false);
  fireEvent.click(button);

  expect(undo).toHaveBeenCalledOnce();
});
