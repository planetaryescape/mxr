import { QueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { BridgeRequestError } from "@/api/client";
import { runLatestUndo, useUndo } from "@/state/undoStore";
import { releaseHeldSend, sendComposeSession } from "../api";
import { forgetPendingSend, rememberPendingSend, resumeSend, takeOverSends } from "./resumeSend";

vi.mock("../api", () => ({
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
      error: vi.fn<() => void>(),
    },
  ),
}));

const reload = () => resumeSend(new QueryClient());

function sendIn(milliseconds: number, draftId = "draft"): void {
  rememberPendingSend({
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
  useUndo.setState({ pendingSendCancel: null });
  vi.clearAllMocks();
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
    expect(releaseHeldSend).toHaveBeenCalledOnce();
    expect(sendComposeSession).toHaveBeenCalledWith(
      "/tmp/draft.md",
      "account",
      undefined,
      4,
      "draft:4",
    );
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
    vi.mocked(releaseHeldSend).mockRejectedValue(new BridgeRequestError(404, "not scheduled"));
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
          waiting.push({ name, grant });
          return Promise.resolve();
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
