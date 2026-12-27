import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { BridgeRequestError, DaemonUnavailableError } from "@/api/client";

import { holdSend, isSendHeld, releaseHeldSend } from "../api";
import { holdInDaemon } from "./heldSend";

vi.mock("../api", () => ({
  holdSend: vi.fn<typeof import("../api").holdSend>(),
  isSendHeld: vi.fn<typeof import("../api").isSendHeld>(),
  releaseHeldSend: vi.fn<typeof import("../api").releaseHeldSend>(),
}));

const hold = () => holdInDaemon({ draftId: "draft", expectedRevision: 3, windowSeconds: 10 });

afterEach(() => {
  vi.useRealTimers();
});

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(holdSend).mockResolvedValue({});
  vi.mocked(isSendHeld).mockResolvedValue(true);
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

test("the page sends while the daemon still holds it, so a closed tab loses nothing", async () => {
  expect(await hold().claim()).toBe("held");
  expect(releaseHeldSend).not.toHaveBeenCalled();
});

test("a send stopped elsewhere is not sent by the page", async () => {
  vi.mocked(isSendHeld).mockResolvedValue(false);
  vi.mocked(releaseHeldSend).mockRejectedValue(
    new BridgeRequestError(404, "no send waiting", "not_found"),
  );
  expect(await hold().claim()).toBe("stopped");
});

test("a refused hold leaves the send with the page and cancels nothing", async () => {
  vi.mocked(holdSend).mockRejectedValue(new BridgeRequestError(422, "not allowed"));
  expect(await hold().release()).toBe("here");
  expect(releaseHeldSend).not.toHaveBeenCalled();
});

test.each([
  ["the daemon was away", new DaemonUnavailableError()],
  ["the answer broke off", new BridgeRequestError(502, "connection closed", "ipc")],
  ["the body broke off", new SyntaxError("Unexpected end of JSON input")],
])("a hold whose answer was lost because %s is still cancelled", async (_why, error) => {
  vi.mocked(holdSend).mockRejectedValue(error);
  expect(await hold().release()).toBe("here");
  expect(releaseHeldSend).toHaveBeenCalledOnce();
});

const NOT_WAITING = new BridgeRequestError(404, "no send waiting", "not_found");
const STARTED = new BridgeRequestError(422, "too late", "invalid_request");

test.each([
  ["held, and the daemon started it", {}, STARTED, "daemon"],
  ["held, and someone stopped it", {}, NOT_WAITING, "stopped"],
  ["held, and the daemon is away", {}, new DaemonUnavailableError(), "unreachable"],
  ["never landed", new DaemonUnavailableError(), NOT_WAITING, "here"],
  [
    "perhaps held, and the daemon is away",
    new DaemonUnavailableError(),
    new DaemonUnavailableError(),
    "unsure",
  ],
] as const)("%s", async (_case, held, released, expected) => {
  if (held instanceof Error) vi.mocked(holdSend).mockRejectedValue(held);
  vi.mocked(releaseHeldSend).mockRejectedValue(released);
  expect(await hold().release()).toBe(expected);
});

test("a stop asked for while the daemon is away is made when it is back", async () => {
  vi.useFakeTimers();
  vi.mocked(releaseHeldSend)
    .mockRejectedValueOnce(new DaemonUnavailableError())
    .mockResolvedValueOnce({});
  const released = hold().releaseWhenBack();
  await vi.advanceTimersByTimeAsync(5_000);
  expect(await released).toBe("here");
  expect(releaseHeldSend).toHaveBeenCalledTimes(2);
});

test("a stop that gets no answer is asked for again until there is one", async () => {
  vi.useFakeTimers();
  vi.mocked(releaseHeldSend)
    .mockRejectedValueOnce(new BridgeRequestError(500, "no answer"))
    .mockRejectedValueOnce(new DaemonUnavailableError())
    .mockRejectedValueOnce(STARTED);
  const stopped = hold().stop();
  await vi.advanceTimersByTimeAsync(4_000);
  expect(await stopped).toBe("daemon");
});

test("a stop is asked for as long as mxr is away, and ends when it refuses", async () => {
  vi.useFakeTimers();
  vi.mocked(releaseHeldSend).mockRejectedValue(new DaemonUnavailableError());
  const done = vi.fn<(released: string) => void>();
  void hold().stop().then(done);
  await vi.advanceTimersByTimeAsync(60 * 60_000);
  expect(done).not.toHaveBeenCalled();
  vi.mocked(releaseHeldSend).mockRejectedValue(
    new BridgeRequestError(409, "another mailbox", "workspace_conflict"),
  );
  await vi.advanceTimersByTimeAsync(2_000);
  expect(done).toHaveBeenCalledExactlyOnceWith("refused");
});

test("a refused release leaves a letter that mxr holds with mxr", async () => {
  vi.mocked(isSendHeld).mockResolvedValue(false);
  vi.mocked(releaseHeldSend).mockRejectedValue(new BridgeRequestError(409, "another mailbox"));
  expect(await hold().claim()).toBe("unreachable");
});
