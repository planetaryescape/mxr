import { onlineManager, QueryClient, QueryObserver } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, test, vi, type Mock } from "vitest";

import { DaemonUnavailableError, mxr } from "@/api/client";

import {
  isDaemonDown,
  probeDaemon,
  readAgainAfterGap,
  refuseWhileDaemonDown,
  resetDaemonAvailabilityForTest,
  startDaemonAvailability,
} from "./daemonAvailability";

vi.mock("@/lib/localHandshake", () => ({
  tryLocalHandshake: vi.fn<() => Promise<string>>(async () => "test-token"),
}));

vi.mock("@/lib/tokenStorage", () => ({
  clearToken: vi.fn<() => void>(),
  getBridgeBaseUrl: () => "http://127.0.0.1:7777",
  getToken: () => "test-token",
}));

interface AvailabilitySocket {
  state: string;
  reconnectNow: Mock<() => void>;
  setPaused: Mock<(paused: boolean) => void>;
  eventListener: ((event: { type: string; deadline_at: number }) => void) | undefined;
  listener: ((status: { state: string }) => void) | undefined;
}

const socket = vi.hoisted<AvailabilitySocket>(() => ({
  state: "connected",
  reconnectNow: vi.fn<() => void>(),
  setPaused: vi.fn<(paused: boolean) => void>(),
  eventListener: undefined,
  listener: undefined,
}));
vi.mock("@/lib/ws", () => ({
  daemonEvents: {
    getStatus: () => ({ state: socket.state }),
    subscribe: (listener: (event: { type: string; deadline_at: number }) => void) => {
      socket.eventListener = listener;
      return () => {
        socket.eventListener = undefined;
      };
    },
    onStatus: (listener: (status: { state: string }) => void) => {
      socket.listener = listener;
      return () => {
        socket.listener = undefined;
      };
    },
    reconnectNow: socket.reconnectNow,
    setPaused: socket.setPaused,
  },
}));

const toast = vi.hoisted(() => ({ warning: vi.fn<(message: string, options?: object) => void>() }));
vi.mock("sonner", () => ({ toast }));

let daemonUp = true;
const fetchMock = vi.fn<(input: string) => Promise<Response>>(async () => {
  if (!daemonUp) throw new TypeError("Failed to fetch");
  return new Response("{}", { status: 200 });
});

let stop: () => void;

beforeEach(() => {
  vi.useFakeTimers();
  daemonUp = true;
  fetchMock.mockClear();
  toast.warning.mockClear();
  socket.state = "connected";
  socket.reconnectNow.mockClear();
  vi.stubGlobal("fetch", fetchMock);
  resetDaemonAvailabilityForTest();
});

afterEach(() => {
  stop?.();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

async function settle(): Promise<void> {
  await vi.advanceTimersByTimeAsync(0);
}

describe("daemon availability", () => {
  test("a worker offline response is not an answer from a live daemon", async () => {
    stop = startDaemonAvailability(new QueryClient());
    fetchMock.mockImplementationOnce(async () =>
      Response.json(
        { error: "not saved", code: "offline_not_cached" },
        { status: 503, headers: { "x-mxr-offline": "1" } },
      ),
    );
    await probeDaemon();
    await settle();
    expect(isDaemonDown()).toBe(true);
    expect(onlineManager.isOnline()).toBe(false);
  });

  test("an unanswered request probes; only a failed probe marks the daemon down", async () => {
    stop = startDaemonAvailability(new QueryClient());
    daemonUp = false;
    await expect(mxr().get("/api/v1/mail/desk")).rejects.toBeInstanceOf(DaemonUnavailableError);
    await settle();
    expect(fetchMock.mock.calls.map(([url]) => url)).toContain(
      "http://127.0.0.1:7777/api/v1/admin/status",
    );
    expect(isDaemonDown()).toBe(true);
    expect(onlineManager.isOnline()).toBe(false);
  });

  test("a daemon that answers once while it stops is still found stopped at the next failed reconnect", async () => {
    stop = startDaemonAvailability(new QueryClient());
    socket.listener?.({ state: "connected" });
    socket.listener?.({ state: "reconnecting" });
    await settle();
    expect(isDaemonDown()).toBe(false);

    daemonUp = false;
    socket.listener?.({ state: "reconnecting" });
    await settle();
    expect(isDaemonDown()).toBe(true);
  });

  test("a change is refused, and said so, only while the daemon is down", async () => {
    stop = startDaemonAvailability(new QueryClient());
    expect(refuseWhileDaemonDown("archive")).toBe(false);
    expect(toast.warning).not.toHaveBeenCalled();

    daemonUp = false;
    await probeDaemon();
    expect(refuseWhileDaemonDown("archive")).toBe(true);
    expect(toast.warning).toHaveBeenCalledWith("Can't archive while mxr is unavailable", {
      id: "daemon-down-refusal",
      description: "Nothing changed. Try again once it's back.",
    });
  });

  describe("after a restart", () => {
    const read = vi.fn<() => Promise<string>>(async () => "mail");
    let queryClient: QueryClient;
    let stopReading: () => void;

    beforeEach(async () => {
      read.mockClear();
      queryClient = new QueryClient();
      queryClient.mount();
      const page = new QueryObserver(queryClient, {
        queryKey: ["mailbox"],
        queryFn: read,
        staleTime: 30_000,
        networkMode: "offlineFirst",
      });
      stopReading = page.subscribe(() => undefined);
      await settle();
      stop = startDaemonAvailability(queryClient);
      daemonUp = false;
      socket.state = "reconnecting";
      socket.listener?.({ state: "reconnecting" });
      await settle();
      daemonUp = true;
    });

    afterEach(() => {
      stopReading();
      queryClient.unmount();
    });

    test("the page is read once, though the stream comes back and reports a gap", async () => {
      expect(isDaemonDown()).toBe(true);
      expect(read).toHaveBeenCalledTimes(1);
      await probeDaemon();
      expect(isDaemonDown()).toBe(false);
      expect(socket.reconnectNow).toHaveBeenCalled();
      socket.state = "connected";
      socket.listener?.({ state: "connected" });
      readAgainAfterGap(queryClient);
      await vi.advanceTimersByTimeAsync(5_000);
      expect(read).toHaveBeenCalledTimes(2);
      expect(onlineManager.isOnline()).toBe(true);
    });

    test("the page is read even if the stream does not come back", async () => {
      await probeDaemon();
      await vi.advanceTimersByTimeAsync(2_000);
      expect(read).toHaveBeenCalledTimes(2);

      socket.state = "connected";
      socket.listener?.({ state: "connected" });
      await vi.advanceTimersByTimeAsync(2_000);
      expect(read).toHaveBeenCalledTimes(3);
    });
  });
});
