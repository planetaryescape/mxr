import { act, render, screen, waitFor } from "@testing-library/react";
import { toast } from "sonner";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { Toaster } from "@/components/ui/sonner";
import { useBulkProgress } from "@/state/bulkProgressStore";

import { useUndo } from "@/state/undoStore";

import { startBulkProgress } from "./bulkProgress";
import { announcePending, claimUndo, offerUndo } from "./mailUndo";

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
      toast.info("Moved 400 messages to Trash", { id: id ?? undefined, description: undefined });
    });
    await screen.findByText("Moved 400 messages to Trash");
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

  test("a change that waits for another says so until its turn comes", async () => {
    let first!: ReturnType<typeof startBulkProgress>;
    let second!: ReturnType<typeof startBulkProgress>;
    act(() => {
      first = startBulkProgress("Archiving 805 messages", 805);
      first.start();
      second = startBulkProgress("Archiving 300 messages", 300);
    });
    expect(await screen.findByText("Waiting for the change before it")).toBeInTheDocument();
    expect(screen.getByText("0 of 805")).toBeInTheDocument();

    act(() => second.start());
    expect(screen.queryByText("Waiting for the change before it")).toBeNull();
    expect(screen.getByText("0 of 300")).toBeInTheDocument();
  });

  test("Undo during the change answers in the same toast at once, and is not offered twice", async () => {
    let batch!: ReturnType<typeof startBulkProgress>;
    const undo = vi.fn<() => void>(() => batch.undoWhenDone());
    act(() => {
      batch = startBulkProgress("Archiving 400 messages", 400, undo);
    });
    const button = await screen.findByRole("button", { name: /Undo/ });
    const card = shown()[0];
    act(() => button.click());

    expect(undo).toHaveBeenCalledOnce();
    expect(await screen.findByText("Undoing when this finishes")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Undo/ })).toBeNull();
    act(() => batch.report(200, 400));
    expect(screen.getByText("Undoing when this finishes")).toBeInTheDocument();
    expect(shown()).toEqual([card]);
  });

  test("Undoing… stays on screen until a small change is answered", async () => {
    const claim = claimUndo({ touchesMail: false });
    act(() => announcePending("archive", "Archived: Lunch, Ada", claim));
    await screen.findByText("Archived: Lunch, Ada");
    act(() => void useUndo.getState().lastUndo?.());
    await screen.findByText("Undoing…");
    await new Promise((resolve) => setTimeout(resolve, 900));
    expect(screen.getByText("Undoing…")).toBeInTheDocument();
    act(() => claim.settle(null));
  });

  test("Undo keeps the same toast from the change to Undone", async () => {
    const claim = claimUndo({ touchesMail: false });
    let answer!: (done: boolean) => void;
    act(() => {
      claim.settle(
        offerUndo(
          "archive",
          "Archived 400 messages",
          "mutation-1",
          async (_expiresAt, toastId) => {
            const done = await new Promise<boolean>((resolve) => (answer = resolve));
            toast.success("Undone", { id: toastId });
            return done;
          },
          claim.run,
        ),
      );
    });
    await screen.findByText("Archived 400 messages");
    const card = shown()[0];
    act(() => void useUndo.getState().lastUndo?.());
    await screen.findByText("Undoing…");
    expect(shown()).toEqual([card]);
    expect(screen.queryByText("Archived 400 messages")).toBeNull();
    expect(screen.queryByRole("button", { name: /Undo/ })).toBeNull();

    await act(async () => answer(true));
    await screen.findByText("Undone");
    expect(shown()).toEqual([card]);
  });

  test("Undoing… closes when the undo has nothing more to say", async () => {
    const claim = claimUndo({ touchesMail: false });
    act(() => {
      claim.settle(
        offerUndo("archive", "Archived 1 message", "mutation-2", async () => false, claim.run),
      );
    });
    await screen.findByText("Archived 1 message");
    await act(async () => void (await useUndo.getState().lastUndo?.()));
    await waitFor(() => expect(screen.queryByText("Undoing…")).toBeNull());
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
