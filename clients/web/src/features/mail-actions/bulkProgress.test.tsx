import { act, render, screen, waitFor } from "@testing-library/react";
import { toast } from "sonner";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { Toaster } from "@/components/ui/sonner";
import { useBulkProgress } from "@/state/bulkProgressStore";

import { startBulkProgress } from "./bulkProgress";

const shown = () => [...document.querySelectorAll<HTMLElement>("[data-sonner-toast]")];
const front = () => shown().find((item) => item.dataset.front === "true");

describe("bulk progress", () => {
  beforeEach(() => {
    vi.stubGlobal("matchMedia", () => ({
      matches: false,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
    }));
    render(<Toaster />);
  });

  afterEach(async () => {
    useBulkProgress.setState({ toastId: null, batches: [] });
    act(() => {
      for (const open of toast.getToasts()) toast.dismiss(open.id);
    });
    await waitFor(() => {
      if (shown().length > 0) throw new Error("a toast is still open");
    });
    vi.unstubAllGlobals();
  });

  test("one toast carries the whole batch, and the same toast becomes the answer", async () => {
    let batch!: ReturnType<typeof startBulkProgress>;
    act(() => {
      batch = startBulkProgress("Moving 400 messages to Trash", 400);
    });
    const meter = await screen.findByRole("progressbar", { name: "Moving 400 messages to Trash" });
    const card = shown()[0];
    expect(meter).toHaveAttribute("aria-valuenow", "0");

    act(() => batch.report(100, 400));
    act(() => batch.report(300, 400));

    expect(meter).toHaveAttribute("aria-valuenow", "300");
    expect(screen.getByText("300 of 400")).toBeInTheDocument();
    expect(shown()).toEqual([card]);

    act(() => {
      const id = batch.finish();
      toast.info("Moved to Trash 400 messages", { id: id ?? undefined, description: undefined });
    });
    await screen.findByText("Moved to Trash 400 messages");
    expect(shown()).toEqual([card]);
    expect(screen.queryByRole("progressbar")).toBeNull();
  });

  test("two batches at once share one toast that stays put", async () => {
    let first!: ReturnType<typeof startBulkProgress>;
    let second!: ReturnType<typeof startBulkProgress>;
    act(() => {
      first = startBulkProgress("Marking 400 messages as read", 400);
    });
    await screen.findByRole("progressbar");
    const card = shown()[0];
    act(() => {
      second = startBulkProgress("Moving 300 messages to Trash", 300);
    });
    act(() => first.report(100, 400));
    act(() => second.report(100, 300));

    expect(await screen.findByText("Making 2 changes")).toBeInTheDocument();
    expect(screen.getAllByRole("progressbar")).toHaveLength(2);
    expect(shown()).toEqual([card]);

    act(() => {
      expect(first.finish()).toBeNull();
    });
    expect(await screen.findByText("Moving 300 messages to Trash")).toBeInTheDocument();
    expect(screen.getAllByRole("progressbar")).toHaveLength(1);
    act(() => {
      expect(second.finish()).not.toBeNull();
    });
  });

  test("another toast passes in front and the progress is still there after it", async () => {
    let batch!: ReturnType<typeof startBulkProgress>;
    act(() => {
      batch = startBulkProgress("Archiving 400 messages", 400);
    });
    await screen.findByRole("progressbar");
    const card = shown()[0];
    act(() => void toast.info("Starred", { id: "starred" }));
    await waitFor(() => expect(front()).toHaveTextContent("Starred"));
    act(() => batch.report(200, 400));
    expect(shown()).toContain(card);

    act(() => void toast.dismiss("starred"));
    await waitFor(() => expect(shown()).toEqual([card]));
    expect(screen.getByText("200 of 400")).toBeInTheDocument();
    act(() => {
      expect(batch.finish()).not.toBeNull();
    });
  });

  test("a batch that ends behind another toast leaves its answer to a new toast in front", async () => {
    let batch!: ReturnType<typeof startBulkProgress>;
    act(() => {
      batch = startBulkProgress("Archiving 400 messages", 400);
    });
    await screen.findByRole("progressbar");
    act(() => void toast.info("Starred", { id: "starred" }));
    await waitFor(() => expect(front()).toHaveTextContent("Starred"));

    act(() => {
      expect(batch.finish()).toBeNull();
    });
    await waitFor(() => expect(screen.queryByRole("progressbar")).toBeNull());
  });

  test("closing the toast keeps it closed while the work goes on", async () => {
    let batch!: ReturnType<typeof startBulkProgress>;
    act(() => {
      batch = startBulkProgress("Archiving 400 messages", 400);
    });
    await screen.findByRole("progressbar");
    act(() => void toast.dismiss(useBulkProgress.getState().toastId ?? undefined));
    await waitFor(() => expect(shown()).toHaveLength(0));
    act(() => batch.report(200, 400));
    expect(shown()).toHaveLength(0);
    expect(batch.finish()).toBeNull();
  });
});
