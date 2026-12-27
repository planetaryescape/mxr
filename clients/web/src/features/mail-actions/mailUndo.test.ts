import { beforeEach, describe, expect, it, vi } from "vitest";

const undoMutation = vi.fn<(id: string, expiresAt: number) => Promise<void>>();
vi.mock("@/features/mailbox/api", () => ({
  undoMutation: (id: string, expiresAt: number) => undoMutation(id, expiresAt),
  unsnoozeMessage: vi.fn<() => Promise<void>>(),
}));
vi.mock("./mailQueryInvalidation", () => ({
  invalidateMailQueries: vi.fn<() => Promise<void>>(async () => {}),
  beginMailChange: () => ({ settled: async () => {}, abandoned: () => {} }),
}));
const toastError = vi.fn<(...args: unknown[]) => void>();
vi.mock("sonner", () => ({
  toast: Object.assign(vi.fn<() => void>(), {
    success: vi.fn<() => void>(),
    info: vi.fn<() => void>(),
    message: vi.fn<() => void>(),
    loading: vi.fn<() => void>(),
    error: (...args: unknown[]) => toastError(...args),
    dismiss: vi.fn<() => void>(),
  }),
}));

import { toast } from "sonner";
import { NoAnswerError } from "@/api/client";
import { useUndo } from "@/state/undoStore";
import { announcePending, claimUndo, performUndo, undoAll, undoDeadline } from "./mailUndo";

describe("a partly failed undo", () => {
  beforeEach(() => {
    undoMutation.mockReset();
    toastError.mockReset();
  });

  it("offers u and a Retry that undo the same id again", async () => {
    undoMutation.mockRejectedValueOnce(
      new Error(
        "undo: partly done: restored 3, 1 failed and can be retried with the same undo (x)",
      ),
    );
    const expiresAt = undoDeadline();
    expect(await performUndo("m-1", expiresAt)).toBe(false);
    expect(toastError).toHaveBeenCalledWith(
      "Some messages weren't restored",
      expect.objectContaining({ action: expect.objectContaining({ label: "Retry" }) }),
    );

    undoMutation.mockResolvedValueOnce(undefined);
    const retry = useUndo.getState().lastUndo;
    expect(retry).toBeTypeOf("function");
    expect(await retry?.()).toBe(true);
    expect(undoMutation.mock.calls.map(([id]) => id)).toEqual(["m-1", "m-1"]);
  });
});

it("an undo without an answer says so, and offers it again", async () => {
  undoMutation.mockReset();
  toastError.mockReset();
  undoMutation.mockRejectedValueOnce(new NoAnswerError());
  expect(await performUndo("m-2", undoDeadline())).toBe(false);
  expect(toastError).toHaveBeenCalledWith(
    "mxr didn't answer the undo",
    expect.objectContaining({ action: expect.objectContaining({ label: "Retry" }) }),
  );
});

it("an undo that starts in time reverses every part, however long it takes", async () => {
  vi.useFakeTimers();
  try {
    undoMutation.mockReset();
    undoMutation.mockImplementation(async (_id, sendBefore) => {
      expect(Date.now()).toBeLessThan(sendBefore);
      vi.advanceTimersByTime(40_000);
    });
    expect(await undoAll(["a", "b", "c", "d"], undoDeadline())).toBe(true);
    expect(undoMutation.mock.calls.map(([id]) => id)).toEqual(["d", "c", "b", "a"]);
  } finally {
    vi.useRealTimers();
  }
});

it("a part that lost its connection can be retried, and a lost part is never called undone", async () => {
  undoMutation.mockReset();
  undoMutation.mockImplementation(async (id) => {
    if (id === "a") throw new Error("undo: window expired for mutation `a`");
    if (id === "b") throw new Error("Failed to fetch");
  });
  expect(await undoAll(["a", "b", "c"], undoDeadline())).toBe(false);
  const retry = useUndo.getState().lastUndo;
  expect(retry).toBeTypeOf("function");

  undoMutation.mockReset();
  undoMutation.mockResolvedValue(undefined);
  toastError.mockReset();
  expect(await retry?.()).toBe(false);
  expect(undoMutation.mock.calls.map(([id]) => id)).toEqual(["b"]);
  expect(toastError).toHaveBeenCalledWith(
    "Part of the batch couldn't be undone",
    expect.anything(),
  );
});

it("u says Undoing at once while the change is still being made", async () => {
  vi.mocked(toast.loading).mockClear();
  const claim = claimUndo({ touchesMail: false });
  announcePending("archive", "Archived: Lunch, Ada", claim);
  const undone = useUndo.getState().lastUndo?.();
  expect(toast.loading).toHaveBeenCalledExactlyOnceWith("Undoing…", expect.anything());

  const reverse = vi.fn<() => Promise<boolean>>().mockResolvedValue(true);
  claim.settle(reverse);
  expect(await undone).toBe(true);
  expect(reverse).toHaveBeenCalledOnce();
});
