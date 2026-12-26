/* @vitest-environment jsdom */

import { act, cleanup, render, screen, within } from "@testing-library/react";
import { toast } from "sonner";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

beforeEach(() => {
  vi.stubGlobal("matchMedia", () => ({
    matches: false,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
    addListener: () => undefined,
    removeListener: () => undefined,
  }));
});

afterEach(async () => {
  const { useWaitingSends } = await import("@/state/waitingSendsStore");
  act(() => {
    toast.dismiss();
    useWaitingSends.setState({ toastId: null, waiting: [], settled: [], askedFor: null });
  });
  cleanup();
  vi.unstubAllGlobals();
});

async function mount() {
  const { Toaster } = await import("@/components/ui/sonner");
  const { showSendCountdown } = await import("./SendCountdown");
  render(<Toaster />);
  return (summary: string, label?: string, onUndo = vi.fn<() => void>()) => ({
    onUndo,
    countdown: showSendCountdown({ seconds: 10, summary, label, draftId: summary, onUndo }),
  });
}

describe("emails waiting to go out", () => {
  test("each keeps its own Undo when another toast comes in between", async () => {
    const send = await mount();
    let first!: ReturnType<typeof send>;
    let second!: ReturnType<typeof send>;
    act(() => {
      first = send("To Sam.");
      second = send("To Jon.");
    });
    await screen.findByText("2 emails waiting");
    await act(async () => {
      toast.success("Archived");
    });

    const rows = within(screen.getByTestId("waiting-sends")).getAllByRole("listitem");
    expect(rows.map((row) => row.textContent)).toEqual([
      expect.stringContaining("To Jon."),
      expect.stringContaining("To Sam."),
    ]);
    act(() => screen.getByRole("button", { name: "Undo send. To Sam." }).click());
    expect(first.onUndo).toHaveBeenCalledOnce();
    expect(second.onUndo).not.toHaveBeenCalled();
  });

  test("one that went out is told beside the one that still waits", async () => {
    const send = await mount();
    await act(async () => {
      const sam = send("To Sam.");
      send("To Jon.");
      sam.countdown.close();
      expect(sam.countdown.tellBesideOthers("sent")).toBe(true);
    });
    await screen.findByText("1 email waiting");
    expect(screen.getByText("Sent", { exact: false }).textContent).toContain("To Sam.");
  });

  test("asked for again, it comes back in front with its Undo and the reason", async () => {
    const send = await mount();
    const { showStillSending } = await import("./SendCountdown");
    let sam!: ReturnType<typeof send>;
    act(() => {
      sam = send("To Sam.");
    });
    await act(async () => {
      toast.success("Archived");
    });
    act(() => expect(showStillSending("To Sam.")).toBe(true));
    const reason = await screen.findByText(/still sending/);
    const front = reason.closest<HTMLElement>("[data-sonner-toast]")!;
    expect(front.textContent).toContain("To Sam.");
    expect(front.dataset.front).toBe("true");
    act(() => within(front).getByRole("button", { name: /Undo/ }).click());
    expect(sam.onUndo).toHaveBeenCalledOnce();
    expect(showStillSending("To Jon.")).toBe(false);
  });

  test("two to the same person are told apart by their subject", async () => {
    const send = await mount();
    act(() => {
      send("To Sam, from Alex.", "Sam · Keys");
      send("To Sam, from Alex.", "Sam · Rent");
    });
    await screen.findByText("2 emails waiting");
    expect(screen.getByRole("button", { name: "Undo send. Sam · Keys" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Undo send. Sam · Rent" })).toBeTruthy();
  });
});
