import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import type { DaemonEvent } from "@/api/events";
import { resetWorkspaceOwnerForTest } from "@/lib/workspaceOwner";
import { DaemonEventClient, type ConnectionState } from "./ws";

vi.mock("@/lib/tokenStorage", () => ({
  getBridgeBaseUrl: () => "http://127.0.0.1:7777",
  getToken: () => "test-token",
  onTokenChange: () => () => {},
}));

vi.mock("@/lib/localHandshake", () => ({
  tryLocalHandshake: vi.fn<() => Promise<string | undefined>>(async () => undefined),
}));

type Grant = () => Promise<void>;
interface Held {
  reject: (error: Error) => void;
}

class FakeLocks {
  private held: Held | undefined;
  private queue: Array<{ run: () => void }> = [];

  request(_name: string, options: LockOptions, grant: Grant): Promise<void> {
    return new Promise<void>((resolve, reject) => {
      const run = () => {
        const held: Held = { reject };
        this.held = held;
        void grant().then(() => {
          resolve();
          if (this.held !== held) return;
          this.held = undefined;
          this.queue.shift()?.run();
        });
      };
      if (options.steal) {
        this.held?.reject(new DOMException("stolen", "AbortError"));
        run();
        return;
      }
      if (!this.held) {
        run();
        return;
      }
      const waiting = { run };
      this.queue.push(waiting);
      options.signal?.addEventListener("abort", () => {
        this.queue = this.queue.filter((item) => item !== waiting);
        reject(new DOMException("aborted", "AbortError"));
      });
    });
  }
}

const channels = new Set<FakeChannel>();
const frozen = new Set<FakeChannel>();
class FakeChannel extends EventTarget {
  constructor(readonly name: string) {
    super();
    channels.add(this);
  }
  postMessage(data: unknown) {
    if (frozen.has(this)) return;
    for (const other of channels) {
      if (other === this || other.name !== this.name || frozen.has(other)) continue;
      queueMicrotask(() =>
        other.dispatchEvent(new MessageEvent("message", { data: structuredClone(data) })),
      );
    }
  }
  close() {
    channels.delete(this);
  }
}

interface OpenStream {
  lastEventId: string | null;
  open: boolean;
  send: (frame: string) => void;
}

const frame = (id: number, event: string) =>
  `id: boot-1:${id}\nevent: daemon\ndata: {"event":"${event}"}\n\n`;

describe("one event stream for all tabs", () => {
  const originalFetch = globalThis.fetch;
  const originalChannel = globalThis.BroadcastChannel;
  let streams: OpenStream[];
  let tabs: DaemonEventClient[];

  beforeEach(() => {
    vi.useFakeTimers();
    window.sessionStorage.clear();
    resetWorkspaceOwnerForTest();
    channels.clear();
    frozen.clear();
    streams = [];
    tabs = [];
    Object.defineProperty(navigator, "locks", { configurable: true, value: new FakeLocks() });
    globalThis.BroadcastChannel = FakeChannel as unknown as typeof BroadcastChannel;
    globalThis.fetch = (async (_url: RequestInfo | URL, init?: RequestInit) => {
      const encoder = new TextEncoder();
      const stream: OpenStream = {
        lastEventId: new Headers(init?.headers).get("Last-Event-ID"),
        open: true,
        send: () => undefined,
      };
      const body = new ReadableStream<Uint8Array>({
        start(controller) {
          stream.send = (text) => controller.enqueue(encoder.encode(text));
        },
        cancel() {
          stream.open = false;
        },
      });
      streams.push(stream);
      return new Response(body, { headers: { "content-type": "text/event-stream" } });
    }) as typeof fetch;
  });

  afterEach(async () => {
    for (const tab of tabs) tab.stop();
    await vi.advanceTimersByTimeAsync(0);
    globalThis.fetch = originalFetch;
    globalThis.BroadcastChannel = originalChannel;
    Reflect.deleteProperty(navigator, "locks");
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  async function openTab() {
    const tab = new DaemonEventClient();
    const events: DaemonEvent["type"][] = [];
    const states: ConnectionState[] = [];
    tab.subscribe((event) => events.push(event.type));
    tab.onStatus(({ state }) => {
      if (states.at(-1) !== state) states.push(state);
    });
    tab.start();
    tabs.push(tab);
    await vi.advanceTimersByTimeAsync(10);
    return { tab, events, states };
  }

  const openStreams = () => streams.filter((stream) => stream.open);

  test("seven tabs hold one connection and every tab gets every event", async () => {
    const opened: Awaited<ReturnType<typeof openTab>>[] = [];
    await Array.from({ length: 7 }).reduce<Promise<void>>(
      (done) => done.then(async () => void opened.push(await openTab())),
      Promise.resolve(),
    );
    expect(openStreams()).toHaveLength(1);
    expect(opened.map(({ tab }) => tab.getStatus().state)).toEqual(Array(7).fill("connected"));

    streams[0]!.send(frame(1, "MailChanged"));
    await vi.advanceTimersByTimeAsync(0);
    expect(opened.map(({ events }) => events)).toEqual(Array(7).fill(["MailChanged"]));
  });

  test("closing the tab that holds the stream hands it over from the last event", async () => {
    const first = await openTab();
    const second = await openTab();
    streams[0]!.send(frame(4, "MailChanged"));
    await vi.advanceTimersByTimeAsync(0);

    first.tab.stop();
    await vi.advanceTimersByTimeAsync(10);
    expect(openStreams()).toHaveLength(1);
    expect(streams[1]!.lastEventId).toBe("boot-1:4");
    streams[1]!.send(frame(5, "ContactsRefreshed"));
    await vi.advanceTimersByTimeAsync(0);

    expect(second.events).toEqual(["MailChanged", "ContactsRefreshed"]);
    expect(second.states.slice(second.states.indexOf("connected"))).toEqual(["connected"]);
  });

  test("a handover with no last event reports a gap, so mail is read again", async () => {
    const first = await openTab();
    const second = await openTab();
    first.tab.stop();
    await vi.advanceTimersByTimeAsync(10);
    expect(second.states.slice(-3)).toEqual(["connected", "connecting", "connected"]);
  });

  test("a visible tab takes the stream from a frozen one", async () => {
    await openTab();
    frozen.add([...channels][0]!);
    const second = await openTab();
    expect(second.tab.getStatus().state).toBe("connecting");

    await vi.advanceTimersByTimeAsync(40_000);
    expect(second.tab.getStatus().state).toBe("connected");
    expect(openStreams()).toHaveLength(1);
  });

  test("a hidden tab still gets new mail, so its notification is sent", async () => {
    vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    await openTab();
    const second = await openTab();
    streams[0]!.send(frame(1, "NewMessages"));
    await vi.advanceTimersByTimeAsync(120_000);
    expect(second.events).toEqual(["NewMessages"]);
  });

  test("a tab that finds mxr back makes the holder connect again", async () => {
    const first = await openTab();
    const second = await openTab();
    first.tab.setPaused(true);
    second.tab.reconnectNow();
    await vi.advanceTimersByTimeAsync(10);
    expect(streams).toHaveLength(2);
    expect(openStreams()).toHaveLength(1);
    expect(second.tab.getStatus().state).toBe("connected");
  });
});
