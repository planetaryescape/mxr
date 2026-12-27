import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { toast } from "sonner";

import { DaemonUnavailableError } from "@/api/client";
import { NONE_HIDDEN } from "@/features/modes/modeDone";
import { isSettling } from "@/features/modes/settling";
import { runLatestUndo, useUndo } from "@/state/undoStore";

import { announceChangeFailure } from "./changeFailure";
import { replyLaterNow } from "./notNow";

const setReplyLater = vi.hoisted(() => vi.fn<(id: string, on: boolean) => Promise<void>>());
vi.mock("@/features/reply-queue/api", () => ({ setReplyLater }));

beforeEach(() => {
  setReplyLater.mockReset();
  setReplyLater.mockResolvedValue();
  useUndo.getState().clear();
});
afterEach(() => {
  vi.restoreAllMocks();
});

test("a lost reply is reported as not confirmed, a refusal as failed", () => {
  const warning = vi.spyOn(toast, "warning");
  const error = vi.spyOn(toast, "error");
  announceChangeFailure("Couldn't mark it done", new DaemonUnavailableError());
  expect(warning).toHaveBeenCalledTimes(1);
  expect(error).not.toHaveBeenCalled();
  announceChangeFailure("Couldn't mark it done", new Error("the mail server refused"));
  expect(warning).toHaveBeenCalledTimes(1);
  expect(error).toHaveBeenCalledWith("Couldn't mark it done", {
    description: "the mail server refused",
  });
});

test("the undo key takes back Later, not the change before it", async () => {
  const earlier = vi.fn<() => Promise<boolean>>(async () => true);
  useUndo.getState().recordUndo(earlier, "m-earlier", Date.now() + 60_000);
  await replyLaterNow("m1");
  await runLatestUndo();
  expect(setReplyLater.mock.calls).toEqual([
    ["m1", true],
    ["m1", false],
  ]);
  expect(earlier).not.toHaveBeenCalled();
});

test("a pending change settles its own place and Now, and no other", () => {
  const pending = { ...NONE_HIDDEN, messages: new Set(["t1"]) };
  const none = { todos: false, notices: false };
  const places = ["now", "messages", "todo", "updates", "inbox"];
  expect(places.filter((place) => isSettling(place, pending, none))).toEqual(["now", "messages"]);
  expect(places.filter((place) => isSettling(place, NONE_HIDDEN, none))).toEqual([]);
});
