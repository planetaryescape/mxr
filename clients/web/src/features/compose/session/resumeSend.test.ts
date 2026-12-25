import { QueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { BridgeRequestError } from "@/api/client";
import { runLatestUndo, useUndo } from "@/state/undoStore";
import { releaseHeldSend, sendComposeSession } from "../api";
import { rememberPendingSend, resumeSend } from "./resumeSend";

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

function sendIn(milliseconds: number): void {
  rememberPendingSend({
    draftPath: "/tmp/draft.md",
    draftId: "draft",
    accountId: "account",
    expectedRevision: 4,
    operationId: "draft:4",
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
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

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
  const taken = new Set<string>();

  function shareLocks(): void {
    taken.clear();
    vi.stubGlobal("navigator", {
      ...navigator,
      locks: {
        request: async (name: string, ...rest: unknown[]) => {
          const run = rest.at(-1) as (lock: object | null) => unknown;
          if (taken.has(name)) return run(null);
          taken.add(name);
          await run({ name });
          taken.delete(name);
        },
      },
    });
  }

  test("gets its countdown and Undo back in the next tab", async () => {
    shareLocks();
    sendIn(6_000);
    taken.clear();
    reload();
    expect(toast).toHaveBeenCalledOnce();
    await vi.advanceTimersByTimeAsync(6_000);
    expect(sendComposeSession).toHaveBeenCalledOnce();
    expect(taken.size).toBe(0);
  });

  test("stays with its own tab while that tab is open", async () => {
    shareLocks();
    sendIn(6_000);
    reload();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(toast).not.toHaveBeenCalled();
    expect(sendComposeSession).not.toHaveBeenCalled();
  });
});
