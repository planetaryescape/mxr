import { QueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { runLatestUndo, useUndo } from "@/state/undoStore";
import { useWaitingSends } from "@/state/waitingSendsStore";
import { BridgeRequestError, DaemonUnavailableError } from "@/api/client";
import { isSendHeld, releaseHeldSend, sendComposeSession } from "../api";
import {
  forgetPendingSend,
  rememberPendingSend,
  rememberStop,
  resumeSend,
  sayWhileStopping,
  takeOverSends,
  type PendingSend,
} from "./resumeSend";

vi.mock("../api", () => ({
  holdSend: vi.fn<typeof import("../api").holdSend>(),
  isSendHeld: vi.fn<typeof import("../api").isSendHeld>(),
  releaseHeldSend: vi.fn<typeof import("../api").releaseHeldSend>(),
  rememberComposeBinding: vi.fn<typeof import("../api").rememberComposeBinding>(),
  sendComposeSession: vi.fn<typeof import("../api").sendComposeSession>(),
}));
vi.mock("@/features/drafts/sendOutcomes", () => ({
  prepareReviewedSend: vi.fn<(reference: unknown) => Promise<unknown>>(
    async (reference) => reference,
  ),
  retainSendReference: vi.fn<() => void>(),
}));
vi.mock("sonner", () => ({
  toast: Object.assign(
    vi.fn<() => string>(() => "countdown"),
    {
      dismiss: vi.fn<() => void>(),
      success: vi.fn<() => void>(),
      info: vi.fn<() => void>(),
      warning: vi.fn<() => void>(),
      error: vi.fn<() => void>(),
    },
  ),
}));

const reload = () => resumeSend(new QueryClient());

function sendIn(
  milliseconds: number,
  draftId = "draft",
  remember: (send: PendingSend) => void = rememberPendingSend,
): void {
  remember({
    draftPath: `/tmp/${draftId}.md`,
    draftId,
    accountId: "account",
    expectedRevision: 4,
    operationId: `${draftId}:4`,
    binding: {
      target: window.location.origin,
      workspace: { workspace_id: "owner", recovery_generation: "generation" },
    },
    summary: "To alice@example.com.",
    deadline: Date.now() + milliseconds,
  });
}

beforeEach(() => {
  vi.useFakeTimers();
  sessionStorage.clear();
  localStorage.clear();
  useUndo.setState({ pendingSends: [], sentAt: 0 });
  useWaitingSends.setState({ toastId: null, waiting: [], settled: [] });
  vi.clearAllMocks();
  vi.mocked(isSendHeld).mockResolvedValue(true);
  vi.mocked(releaseHeldSend).mockResolvedValue({});
  vi.mocked(sendComposeSession).mockResolvedValue({ state: "accepted" } as Awaited<
    ReturnType<typeof sendComposeSession>
  >);
});
afterEach(() => {
  forgetPendingSend("draft");
  forgetPendingSend("second");
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const heardByOtherTabs = () =>
  window.dispatchEvent(
    new StorageEvent("storage", {
      key: "mxr.pendingSend.draft",
      newValue: localStorage.getItem("mxr.pendingSend.draft"),
    }),
  );

describe("a send that was waiting when the page reloaded", () => {
  test("goes out when its own countdown ends, not when the engine's longer hold does", async () => {
    sendIn(6_000);
    reload();
    await vi.advanceTimersByTimeAsync(5_000);
    expect(sendComposeSession).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1_000);
    expect(releaseHeldSend).not.toHaveBeenCalled();
    expect(sendComposeSession).toHaveBeenCalledWith(
      "/tmp/draft.md",
      "account",
      undefined,
      4,
      "draft:4",
      true,
    );
  });

  test("a stop that lands just before it goes is not called a doubt", async () => {
    vi.mocked(sendComposeSession).mockRejectedValue(
      new BridgeRequestError(404, "no send waiting", "send_not_scheduled"),
    );
    sendIn(1_000);
    reload();
    await vi.advanceTimersByTimeAsync(1_000);
    expect(toast.warning).toHaveBeenCalledWith("Not sent", expect.anything());
    expect(toast.error).not.toHaveBeenCalled();
  });

  test("two of them keep their own countdowns, and undo takes them back newest first", async () => {
    sendIn(9_000, "second");
    sendIn(6_000);
    reload();
    const waiting = () => useWaitingSends.getState().waiting.map((send) => send.seconds);
    expect(waiting()).toEqual([6, 9]);

    expect(runLatestUndo()).toBe("send");
    await vi.advanceTimersByTimeAsync(0);
    expect(releaseHeldSend).toHaveBeenLastCalledWith("second", expect.anything());
    expect(waiting()).toEqual([6]);
    expect(useWaitingSends.getState().settled).toEqual([
      expect.objectContaining({ outcome: "stopped" }),
    ]);

    expect(runLatestUndo()).toBe("send");
    await vi.advanceTimersByTimeAsync(20_000);
    expect(releaseHeldSend).toHaveBeenLastCalledWith("draft", expect.anything());
    expect(waiting()).toEqual([]);
    expect(sendComposeSession).not.toHaveBeenCalled();
    expect(runLatestUndo()).toBeNull();
  });

  test("can still be stopped with undo", async () => {
    sendIn(6_000);
    reload();
    expect(runLatestUndo()).toBe("send");
    await vi.advanceTimersByTimeAsync(10_000);
    expect(releaseHeldSend).toHaveBeenCalledOnce();
    expect(sendComposeSession).not.toHaveBeenCalled();
    expect(toast.info).toHaveBeenCalledWith("Send cancelled", expect.anything());
  });

  test("is left alone when the engine no longer holds it", async () => {
    vi.mocked(isSendHeld).mockResolvedValue(false);
    sendIn(1_000);
    reload();
    await vi.advanceTimersByTimeAsync(1_000);
    expect(sendComposeSession).not.toHaveBeenCalled();
  });

  test("is left to the engine when the page comes back much later", async () => {
    sendIn(-60_000);
    reload();
    await vi.advanceTimersByTimeAsync(5_000);
    expect(releaseHeldSend).not.toHaveBeenCalled();
    expect(toast).not.toHaveBeenCalled();
  });

  test("does not come back a second time", async () => {
    sendIn(1_000);
    reload();
    await vi.advanceTimersByTimeAsync(1_000);
    reload();
    await vi.advanceTimersByTimeAsync(2_000);
    expect(sendComposeSession).toHaveBeenCalledOnce();
  });
});

describe("a send that was waiting when its tab closed", () => {
  type Grant = (lock: object | null) => unknown;
  let owner = new Map<string, number>();
  let waiting: { name: string; grant: Grant }[] = [];
  let turn = 0;

  async function give(name: string, grant: Grant): Promise<void> {
    turn += 1;
    const mine = turn;
    owner.set(name, mine);
    await grant({ name });
    if (owner.get(name) === mine) letNextIn(name);
  }

  function letNextIn(name: string): void {
    owner.delete(name);
    const next = waiting.find((queued) => queued.name === name);
    waiting = waiting.filter((queued) => queued !== next);
    if (next) void give(name, next.grant);
  }

  function closeTab(): void {
    const held = Array.from(owner.keys());
    held.forEach(letNextIn);
  }

  function shareLocks(): void {
    owner = new Map();
    waiting = [];
    vi.stubGlobal("navigator", {
      ...navigator,
      locks: {
        request: (name: string, ...rest: unknown[]) => {
          const grant = rest.at(-1) as Grant;
          const options = rest.length > 1 ? (rest[0] as { ifAvailable?: boolean }) : {};
          if (!owner.has(name)) return give(name, grant);
          if (options.ifAvailable) return Promise.resolve(grant(null));
          return new Promise<void>((resolve) => {
            waiting.push({ name, grant: (lock) => Promise.resolve(grant(lock)).finally(resolve) });
          });
        },
      },
    });
  }

  test("gets its countdown and Undo back in the next tab", async () => {
    shareLocks();
    sendIn(6_000);
    closeTab();
    reload();
    expect(toast).toHaveBeenCalledOnce();
    await vi.advanceTimersByTimeAsync(6_000);
    expect(sendComposeSession).toHaveBeenCalledOnce();
    expect(owner.size).toBe(0);
  });

  test("is stored at once, so a tab that closes straight after Send loses nothing", async () => {
    vi.stubGlobal("navigator", {
      ...navigator,
      locks: { request: () => new Promise(() => undefined) },
    });
    sendIn(6_000);
    shareLocks();
    reload();
    expect(toast).toHaveBeenCalledOnce();
  });

  test("keeps its own countdown when another tab sends too", async () => {
    shareLocks();
    sendIn(6_000);
    sendIn(6_000, "second");
    closeTab();
    reload();
    expect(toast).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(6_000);
    expect(vi.mocked(sendComposeSession).mock.calls.map(([path]) => path)).toEqual([
      "/tmp/draft.md",
      "/tmp/second.md",
    ]);
  });

  test("stays with its own tab while that tab is open", async () => {
    shareLocks();
    sendIn(6_000);
    reload();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(toast).not.toHaveBeenCalled();
    expect(sendComposeSession).not.toHaveBeenCalled();
  });

  test("moves to a tab that was already open, once its own tab closes", async () => {
    shareLocks();
    const stop = takeOverSends(new QueryClient());
    sendIn(6_000);
    heardByOtherTabs();
    await vi.advanceTimersByTimeAsync(1_000);
    expect(toast).not.toHaveBeenCalled();
    closeTab();
    await vi.advanceTimersByTimeAsync(3_000);
    expect(toast).toHaveBeenCalledOnce();
    expect(runLatestUndo()).toBe("send");
    await vi.advanceTimersByTimeAsync(10_000);
    expect(sendComposeSession).not.toHaveBeenCalled();
    expect(owner.size).toBe(0);
    stop();
  });

  test("comes back in its own tab after a reload, not in the other open tab", async () => {
    shareLocks();
    const other = new QueryClient();
    const own = new QueryClient();
    const refreshedInOther = vi.spyOn(other, "invalidateQueries");
    const refreshedInOwn = vi.spyOn(own, "invalidateQueries");
    const stop = takeOverSends(other);
    sendIn(6_000);
    heardByOtherTabs();
    await vi.advanceTimersByTimeAsync(1_000);
    closeTab();
    await vi.advanceTimersByTimeAsync(500);
    resumeSend(own);
    await vi.advanceTimersByTimeAsync(10_000);
    expect(toast).toHaveBeenCalledOnce();
    expect(sendComposeSession).toHaveBeenCalledOnce();
    expect(refreshedInOwn).toHaveBeenCalled();
    expect(refreshedInOther).not.toHaveBeenCalled();
    expect(owner.size).toBe(0);
    stop();
  });

  test("moves to a tab opened during the countdown, once its own tab closes", async () => {
    shareLocks();
    sendIn(9_000);
    resumeSend(new QueryClient());
    const stop = takeOverSends(new QueryClient());
    await vi.advanceTimersByTimeAsync(1_000);
    expect(toast).not.toHaveBeenCalled();
    closeTab();
    await vi.advanceTimersByTimeAsync(3_000);
    expect(toast).toHaveBeenCalledOnce();
    expect(runLatestUndo()).toBe("send");
    await vi.advanceTimersByTimeAsync(10_000);
    expect(sendComposeSession).not.toHaveBeenCalled();
    expect(owner.size).toBe(0);
    stop();
  });

  test("shows nothing in the other tab when its own tab finishes it", async () => {
    shareLocks();
    const stop = takeOverSends(new QueryClient());
    sendIn(6_000);
    heardByOtherTabs();
    forgetPendingSend("draft");
    await vi.advanceTimersByTimeAsync(10_000);
    expect(toast).not.toHaveBeenCalled();
    expect(owner.size).toBe(0);
    stop();
  });
});

const leaves = () => {
  const event = new Event("beforeunload", { cancelable: true });
  window.dispatchEvent(event);
  return !event.defaultPrevented;
};

describe("a send that was being stopped when the page went away", () => {
  const pageGoesAway = (draftId = "draft") => {
    const kept = sessionStorage.getItem(`mxr.pendingSend.${draftId}`);
    forgetPendingSend(draftId);
    if (kept) sessionStorage.setItem(`mxr.pendingSend.${draftId}`, kept);
  };

  test.each([
    ["during the countdown", 4_000],
    ["long after it", -600_000],
  ])("is stopped when the page is back %s, and does not leave", async (_when, left) => {
    sendIn(left, "draft", rememberStop);
    pageGoesAway();
    reload();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(releaseHeldSend).toHaveBeenCalledExactlyOnceWith("draft", expect.anything());
    expect(sendComposeSession).not.toHaveBeenCalled();
    expect(toast).not.toHaveBeenCalled();
    expect(toast.info).toHaveBeenCalledExactlyOnceWith("Send cancelled", expect.anything());
    expect(sessionStorage).toHaveLength(0);
  });

  test("says so when it had already left", async () => {
    vi.mocked(releaseHeldSend).mockRejectedValue(new BridgeRequestError(422, "too late"));
    sendIn(4_000, "draft", rememberStop);
    pageGoesAway();
    reload();
    await vi.advanceTimersByTimeAsync(1);
    expect(toast.error).toHaveBeenCalledWith("Too late to stop it", expect.anything());
    expect(toast.info).not.toHaveBeenCalled();
  });

  test("is asked for until mxr answers, and the browser asks before the page closes", async () => {
    vi.mocked(releaseHeldSend)
      .mockRejectedValueOnce(new DaemonUnavailableError())
      .mockRejectedValueOnce(new DaemonUnavailableError())
      .mockResolvedValue({});
    sendIn(6_000);
    reload();
    expect(leaves()).toBe(true);
    expect(runLatestUndo()).toBe("send");
    await vi.advanceTimersByTimeAsync(3_000);
    expect(leaves()).toBe(false);
    expect(sessionStorage.getItem("mxr.pendingSend.draft")).toContain('"stopping":true');
    await vi.advanceTimersByTimeAsync(1_000);
    expect(toast.info).toHaveBeenLastCalledWith("Send cancelled", expect.anything());
    expect(leaves()).toBe(true);
    expect(sessionStorage).toHaveLength(0);
    expect(sendComposeSession).not.toHaveBeenCalled();
  });

  test("tells the person after one second, and again after twenty", async () => {
    const late = vi.fn<() => void>();
    const done = sayWhileStopping("draft", () => "Typing is kept.", late);
    await vi.advanceTimersByTimeAsync(999);
    expect(toast.info).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(toast.info).toHaveBeenLastCalledWith(
      "Stopping the send",
      expect.objectContaining({ description: "Typing is kept." }),
    );
    expect(late).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(19_000);
    expect(late).toHaveBeenCalledOnce();
    expect(toast.info).toHaveBeenLastCalledWith(
      "Stopping the send",
      expect.objectContaining({ description: expect.stringContaining("Keep this page open") }),
    );
    expect(done()).toBe(true);
    expect(toast.dismiss).toHaveBeenCalledWith("stopping-draft");
  });
});
