import { beforeEach, expect, test, vi } from "vitest";

import { DaemonUnavailableError } from "@/api/client";

import { holdSend, releaseHeldSend } from "../api";
import { holdInDaemon } from "./heldSend";

vi.mock("../api", () => ({
  holdSend: vi.fn<typeof import("../api").holdSend>(),
  releaseHeldSend: vi.fn<typeof import("../api").releaseHeldSend>(),
}));

const hold = () => holdInDaemon({ draftId: "draft", expectedRevision: 3, windowSeconds: 10 });

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(holdSend).mockResolvedValue({});
  vi.mocked(releaseHeldSend).mockResolvedValue({});
});

test("the daemon's send time is after the page's window, so the page sends first", () => {
  const before = Date.now();
  hold();
  const [input] = vi.mocked(holdSend).mock.calls[0]!;
  expect(input.sendAt.getTime()).toBeGreaterThanOrEqual(before + 30_000);
});

test("a released send is the page's again", async () => {
  expect(await hold().release()).toBe("here");
});

test("a refused hold leaves the send with the page and cancels nothing", async () => {
  vi.mocked(holdSend).mockRejectedValue(new Error("not allowed"));
  expect(await hold().release()).toBe("here");
  expect(releaseHeldSend).not.toHaveBeenCalled();
});

test("a hold whose answer was lost is still cancelled", async () => {
  vi.mocked(holdSend).mockRejectedValue(new DaemonUnavailableError());
  expect(await hold().release()).toBe("here");
  expect(releaseHeldSend).toHaveBeenCalledOnce();
});

test("a send the daemon already took is not sent again", async () => {
  vi.mocked(releaseHeldSend).mockRejectedValue(new Error("Too late to stop it"));
  expect(await hold().release()).toBe("daemon");
});

test("with the daemon away, the page does not claim it stopped the send", async () => {
  vi.mocked(releaseHeldSend).mockRejectedValue(new DaemonUnavailableError());
  expect(await hold().release()).toBe("unreachable");
});
