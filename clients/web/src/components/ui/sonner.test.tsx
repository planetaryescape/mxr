/* @vitest-environment jsdom */

import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterAll, afterEach, beforeEach, expect, test, vi } from "vitest";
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
const SONNER_REMOVES_MS = 200;
afterAll(() => new Promise((resolve) => setTimeout(resolve, SONNER_REMOVES_MS + 50)));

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

const shown = () =>
  [...document.querySelectorAll('[data-sonner-toast][data-removed="false"][data-visible="true"]')]
    .map((item) => item.querySelector("[data-title]")?.textContent)
    .toSorted();

test("a later success leaves a failure on screen, and takes the place of the last success", async () => {
  render(<Toaster />);
  act(() => void toast.error("Couldn't archive Lease renewal"));
  await screen.findByText("Couldn't archive Lease renewal");
  act(() => void toast.success("Archived: Site visit"));
  await screen.findByText("Archived: Site visit");
  act(() => void toast.success("Archived: Deposit"));
  await waitFor(() =>
    expect(shown()).toEqual(["Archived: Deposit", "Couldn't archive Lease renewal"]),
  );
});

test("the last two failures stay, and an older one makes room", async () => {
  render(<Toaster />);
  act(() => void ["One", "Two", "Three"].map((name) => toast.error(name)));
  await waitFor(() => expect(shown()).toEqual(["Three", "Two"]));
});

test("two newer errors do not evict a Not sent Retry toast", async () => {
  render(<Toaster />);
  act(() => void toast.error("Not sent, because it isn't saved", { id: "not-sent-draft-1" }));
  act(() => void toast.error("Error one"));
  act(() => void toast.error("Error two"));
  await waitFor(() =>
    expect(shown()).toEqual(["Error one", "Error two", "Not sent, because it isn't saved"]),
  );
});

test("a toast that had the focus does not take it back from the field that got it later", async () => {
  render(
    <>
      <button>List</button>
      <textarea aria-label="Letter" />
      <Toaster />
    </>,
  );
  act(() => screen.getByRole("button", { name: "List" }).focus());
  act(() => void toast("Stopping the send"));
  const item = (await screen.findByText("Stopping the send")).closest<HTMLElement>("li")!;
  act(() => item.focus());
  const takesBack = vi.spyOn(screen.getByRole("button", { name: "List" }), "focus");

  act(() => screen.getByLabelText("Letter").focus());

  expect(screen.getByLabelText("Letter")).toHaveFocus();
  expect(takesBack).not.toHaveBeenCalled();
});

test("the focus goes back to where it was when a toast loses it to nothing", async () => {
  render(
    <>
      <button>List</button>
      <Toaster />
    </>,
  );
  act(() => screen.getByRole("button", { name: "List" }).focus());
  act(() => void toast("Archived"));
  const item = (await screen.findByText("Archived")).closest<HTMLElement>("li")!;
  act(() => item.focus());

  act(() => item.blur());

  expect(screen.getByRole("button", { name: "List" })).toHaveFocus();
});
