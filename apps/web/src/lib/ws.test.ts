import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import type { DaemonEvent } from "@/api/events";
import { resetWorkspaceOwnerForTest } from "@/lib/workspaceOwner";
import { DaemonEventClient, parseFrame, SseParser } from "./ws";

vi.mock("@/lib/tokenStorage", () => ({
  getBridgeBaseUrl: () => "http://127.0.0.1:7777",
  getBridgeWsUrl: () => "ws://127.0.0.1:7777",
  getToken: () => "test-token",
  onTokenChange: () => () => {},
}));

vi.mock("@/lib/localHandshake", () => ({
  tryLocalHandshake: vi.fn<() => Promise<string | undefined>>(async () => undefined),
}));

function sseResponse(
  chunks: string[],
  init: { status?: number; headers?: Record<string, string> } = {},
): Response {
  const encoder = new TextEncoder();
  const stream = new ReadableStream<Uint8Array>({
    start(controller) {
      for (const chunk of chunks) {
        controller.enqueue(encoder.encode(chunk));
      }
      controller.close();
    },
  });
  return new Response(stream, {
    status: init.status ?? 200,
    headers: {
      "content-type": "text/event-stream",
      ...init.headers,
    },
  });
}

describe("parseFrame", () => {
  test("a SyncError frame reaches the handlers as a sync failure, not a lost bridge", () => {
    const frame = parseFrame(
      JSON.stringify({
        event: "SyncError",
        account_id: "a-1",
        error: "Provider error: rate limited",
      }),
    );
    expect(frame).toEqual({
      kind: "event",
      event: {
        event: "SyncError",
        type: "SyncError",
        account_id: "a-1",
        error: "Provider error: rate limited",
      },
    });
  });
});

describe("SseParser", () => {
  test("parses multi-chunk events, comments, ids, and reset notices", () => {
    const parser = new SseParser();
    const first = parser.feed(": ping\n\nid: boot-1:1\nevent: dae");
    expect(first).toEqual([{ event: "comment", data: "ping", isComment: true }]);

    const second = parser.feed(
      'mon\ndata: {"event":"ContactsRefreshed"}\n\nevent: reset\nid: boot-2:0\ndata: {"cursor":"boot-2:0","reason":"cannot_calculate_changes"}\n\n',
    );
    expect(second).toEqual([
      {
        id: "boot-1:1",
        event: "daemon",
        data: '{"event":"ContactsRefreshed"}',
        isComment: false,
      },
      {
        id: "boot-2:0",
        event: "reset",
        data: '{"cursor":"boot-2:0","reason":"cannot_calculate_changes"}',
        isComment: false,
      },
    ]);
  });
});

describe("DaemonEventClient SSE transport", () => {
  const originalFetch = globalThis.fetch;
  const originalWebSocket = globalThis.WebSocket;

  beforeEach(() => {
    window.sessionStorage.clear();
    resetWorkspaceOwnerForTest();
  });

  afterEach(() => {
    globalThis.fetch = originalFetch;
    globalThis.WebSocket = originalWebSocket;
    vi.restoreAllMocks();
  });

  test("streams SSE events, persists Last-Event-ID, and replays it on reconnect", async () => {
    const seenHeaders: Array<Record<string, string>> = [];
    const fetchMock = vi.fn<(input: RequestInfo | URL, init?: RequestInit) => Promise<Response>>(
      async (_url, init) => {
        const headers = (init?.headers ?? {}) as Record<string, string>;
        seenHeaders.push({ ...headers });
        if (seenHeaders.length === 1) {
          return sseResponse([
            'id: boot-1:7\nevent: daemon\ndata: {"event":"ContactsRefreshed"}\n\n',
          ]);
        }
        return sseResponse([
          'id: boot-1:8\nevent: daemon\ndata: {"event":"SyncCompleted","account_id":"a-1","messages_synced":2}\n\n',
        ]);
      },
    );
    globalThis.fetch = fetchMock as unknown as typeof fetch;

    const client = new DaemonEventClient();
    const received: DaemonEvent[] = [];
    client.subscribe((event) => received.push(event));

    client.start();
    await vi.waitFor(() => {
      expect(received).toHaveLength(1);
    });
    expect(received[0]?.type).toBe("ContactsRefreshed");
    expect(client.getLastEventId()).toBe("boot-1:7");
    expect(window.sessionStorage.getItem("mxr.events.lastEventId:http://127.0.0.1:7777")).toBe(
      "boot-1:7",
    );

    client.reconnectNow();
    await vi.waitFor(() => {
      expect(received).toHaveLength(2);
    });
    expect(seenHeaders[0]?.["Last-Event-ID"]).toBeUndefined();
    expect(seenHeaders[1]?.["Last-Event-ID"]).toBe("boot-1:7");
    expect(client.getLastEventId()).toBe("boot-1:8");
    client.stop();
  });

  test("handles event: reset by updating cursor and emitting EventsLagged", async () => {
    globalThis.fetch = vi.fn<() => Promise<Response>>(async () =>
      sseResponse([
        'event: reset\nid: boot-2:12\ndata: {"cursor":"boot-2:12","reason":"cannot_calculate_changes"}\n\n',
      ]),
    ) as unknown as typeof fetch;

    const client = new DaemonEventClient();
    const received: DaemonEvent[] = [];
    client.subscribe((event) => received.push(event));

    client.start();
    await vi.waitFor(() => {
      expect(received).toHaveLength(1);
    });
    expect(received[0]).toEqual({
      type: "EventsLagged",
      event: "EventsLagged",
      skipped: 0,
    });
    expect(client.getLastEventId()).toBe("boot-2:12");
    client.stop();
  });

  test.each([404, 405])(
    "falls back to WebSocket when /api/v1/events/stream returns %i",
    async (status) => {
      const openedSockets: Array<{ url: string; protocols: string | string[] | undefined }> = [];
      class FakeWebSocket {
        static OPEN = 1;
        readyState = 1;
        constructor(url: string, protocols?: string | string[]) {
          openedSockets.push({ url, protocols });
        }
        addEventListener() {}
        removeEventListener() {}
        close() {}
      }

      globalThis.WebSocket = FakeWebSocket as unknown as typeof WebSocket;
      globalThis.fetch = vi.fn<() => Promise<Response>>(
        async () => new Response("not found", { status }),
      ) as unknown as typeof fetch;

      const client = new DaemonEventClient();
      client.start();
      await vi.waitFor(() => {
        expect(openedSockets).toHaveLength(1);
      });
      expect(openedSockets[0]).toEqual({
        url: "ws://127.0.0.1:7777/api/v1/events",
        protocols: ["bearer", "test-token"],
      });
      client.stop();
    },
  );
});
