import type { DaemonEvent, DaemonEventHandler } from "@/api/events";
import { tryLocalHandshake } from "@/lib/localHandshake";
import { getBridgeBaseUrl, getBridgeWsUrl, getToken, onTokenChange } from "@/lib/tokenStorage";
import { observeWorkspace, onWorkspaceChanged, parseWorkspace } from "@/lib/workspaceOwner";

export type ConnectionState =
  | "connecting"
  | "connected"
  | "reconnecting"
  | "offline"
  | "unauthorized";

export interface ConnectionStatus {
  state: ConnectionState;
  lastEventAt?: number;
  lastErrorAt?: number;
  errorMessage?: string;
}

type StatusListener = (status: ConnectionStatus) => void;

const HEARTBEAT_MS = 25_000;
const PONG_TIMEOUT_MS = 10_000;
const SSE_IDLE_TIMEOUT_MS = 60_000;
const MIN_BACKOFF_MS = 250;
const MAX_BACKOFF_MS = 30_000;
const STABLE_CONNECTION_MS = 5_000;
const WS_PATH = "/api/v1/events";
const SSE_PATH = "/api/v1/events/stream";
const LAST_EVENT_ID_STORAGE_PREFIX = "mxr.events.lastEventId:";

export interface ParsedSseMessage {
  id?: string;
  event: string;
  data: string;
  isComment: boolean;
}

export class SseParser {
  private buffer = "";
  private eventType = "message";
  private eventId: string | undefined;
  private dataLines: string[] = [];

  feed(chunk: string): ParsedSseMessage[] {
    const out: ParsedSseMessage[] = [];
    this.buffer += chunk.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
    let newlineIndex = this.buffer.indexOf("\n");
    while (newlineIndex !== -1) {
      const line = this.buffer.slice(0, newlineIndex);
      this.buffer = this.buffer.slice(newlineIndex + 1);
      if (line === "") {
        if (
          this.dataLines.length > 0 ||
          this.eventId !== undefined ||
          this.eventType !== "message"
        ) {
          out.push({
            id: this.eventId,
            event: this.eventType,
            data: this.dataLines.join("\n"),
            isComment: false,
          });
        }
        this.eventType = "message";
        this.eventId = undefined;
        this.dataLines = [];
      } else if (line.startsWith(":")) {
        out.push({
          event: "comment",
          data: line.slice(1).trim(),
          isComment: true,
        });
      } else {
        const colon = line.indexOf(":");
        const field = colon === -1 ? line : line.slice(0, colon);
        let value = colon === -1 ? "" : line.slice(colon + 1);
        if (value.startsWith(" ")) value = value.slice(1);
        if (field === "event") {
          this.eventType = value || "message";
        } else if (field === "data") {
          this.dataLines.push(value);
        } else if (field === "id" && !value.includes("\0")) {
          this.eventId = value;
        }
      }
      newlineIndex = this.buffer.indexOf("\n");
    }
    return out;
  }
}

function safeSessionStorage(): Storage | null {
  if (typeof window === "undefined") return null;
  try {
    return window.sessionStorage ?? null;
  } catch {
    return null;
  }
}

function lastEventIdKey(): string {
  return `${LAST_EVENT_ID_STORAGE_PREFIX}${getBridgeBaseUrl()}`;
}

export class DaemonEventClient {
  private socket?: WebSocket;
  private sseAbort?: AbortController;
  private transportMode: "sse" | "ws" = "sse";
  private handlers = new Set<DaemonEventHandler>();
  private statusListeners = new Set<StatusListener>();
  private status: ConnectionStatus = { state: "offline" };
  private heartbeatHandle?: ReturnType<typeof setInterval>;
  private pongTimeoutHandle?: ReturnType<typeof setTimeout>;
  private sseIdleHandle?: ReturnType<typeof setTimeout>;
  private retryHandle?: ReturnType<typeof setTimeout>;
  private retryAttempt = 0;
  private unopenedAbnormalCloses = 0;
  private openedAt?: number;
  private lastChunkAt?: number;
  private lastEventId?: string;
  private wantOpen = false;
  private paused = false;
  private listenersAttached = false;
  private unsubscribeToken: (() => void) | undefined;
  private unsubscribeWorkspace: (() => void) | undefined;

  start(): void {
    this.wantOpen = true;
    this.transportMode = "sse";
    this.lastEventId = this.readStoredLastEventId();
    this.clearTimers();
    this.closeTransports();
    this.unsubscribeToken?.();
    this.unsubscribeToken = onTokenChange(() => {
      this.clearLastEventId();
      this.transportMode = "sse";
      if (this.wantOpen && this.status.state !== "connected") this.reconnectNow();
    });
    this.unsubscribeWorkspace?.();
    this.unsubscribeWorkspace = onWorkspaceChanged(() => {
      this.clearLastEventId();
      if (this.wantOpen) this.reconnectNow();
    });
    this.openTransport();
    if (typeof window !== "undefined" && !this.listenersAttached) {
      window.addEventListener("online", this.onOnline);
      window.addEventListener("offline", this.onOffline);
      window.addEventListener("focus", this.onFocus);
      if (typeof document !== "undefined") {
        document.addEventListener("visibilitychange", this.onVisibilityChange);
      }
      this.listenersAttached = true;
    }
  }

  stop(): void {
    this.wantOpen = false;
    this.unsubscribeToken?.();
    this.unsubscribeToken = undefined;
    this.unsubscribeWorkspace?.();
    this.unsubscribeWorkspace = undefined;
    if (typeof window !== "undefined" && this.listenersAttached) {
      window.removeEventListener("online", this.onOnline);
      window.removeEventListener("offline", this.onOffline);
      window.removeEventListener("focus", this.onFocus);
      if (typeof document !== "undefined") {
        document.removeEventListener("visibilitychange", this.onVisibilityChange);
      }
      this.listenersAttached = false;
    }
    this.clearTimers();
    this.closeTransports();
    this.setStatus({ state: "offline" });
  }

  reconnectNow(): void {
    if (this.paused) return;
    this.clearTimers();
    this.closeTransports();
    this.retryAttempt = 0;
    this.openTransport();
  }

  setPaused(paused: boolean): void {
    if (this.paused === paused) return;
    this.paused = paused;
    if (paused) {
      if (this.retryHandle) {
        clearTimeout(this.retryHandle);
        this.retryHandle = undefined;
      }
      return;
    }
    if (this.wantOpen && this.status.state !== "connected") {
      this.reconnectNow();
    }
  }

  subscribe(handler: DaemonEventHandler): () => void {
    this.handlers.add(handler);
    return () => this.handlers.delete(handler);
  }

  onStatus(listener: StatusListener): () => void {
    this.statusListeners.add(listener);
    listener(this.status);
    return () => this.statusListeners.delete(listener);
  }

  getStatus(): ConnectionStatus {
    return this.status;
  }

  getLastEventId(): string | undefined {
    return this.lastEventId;
  }

  private readStoredLastEventId(): string | undefined {
    const storage = safeSessionStorage();
    if (!storage) return undefined;
    try {
      const value = storage.getItem(lastEventIdKey());
      return value && value.length > 0 ? value : undefined;
    } catch {
      return undefined;
    }
  }

  private persistLastEventId(id: string): void {
    if (!id) return;
    this.lastEventId = id;
    const storage = safeSessionStorage();
    if (!storage) return;
    try {
      storage.setItem(lastEventIdKey(), id);
    } catch {}
  }

  private clearLastEventId(): void {
    this.lastEventId = undefined;
    const storage = safeSessionStorage();
    if (!storage) return;
    try {
      storage.removeItem(lastEventIdKey());
    } catch {}
  }

  private openTransport(): void {
    const token = getToken();
    if (!token) {
      this.setStatus({ state: "unauthorized" });
      return;
    }
    if (this.transportMode === "ws" || typeof fetch !== "function") {
      this.openSocket(token);
      return;
    }
    void this.openSse(token);
  }

  private async openSse(token: string): Promise<void> {
    const controller = new AbortController();
    this.sseAbort = controller;
    this.setStatus({ state: this.retryAttempt > 0 ? "reconnecting" : "connecting" });

    const target = getBridgeBaseUrl();
    const url = `${target}${SSE_PATH}`;
    const headers: Record<string, string> = {
      Accept: "text/event-stream",
      Authorization: `Bearer ${token}`,
    };
    if (this.lastEventId) {
      headers["Last-Event-ID"] = this.lastEventId;
    }

    let response: Response;
    try {
      response = await fetch(url, {
        method: "GET",
        headers,
        credentials: "same-origin",
        signal: controller.signal,
      });
    } catch (err) {
      if (controller.signal.aborted || this.sseAbort !== controller || !this.wantOpen) return;
      this.sseAbort = undefined;
      this.scheduleReconnect(err instanceof Error ? err.message : "stream fetch failed");
      return;
    }

    if (controller.signal.aborted || this.sseAbort !== controller || !this.wantOpen) return;

    const workspaceHeader = response.headers.get("x-mxr-workspace");
    if (workspaceHeader) {
      try {
        const workspace = parseWorkspace(JSON.parse(workspaceHeader));
        if (workspace) observeWorkspace({ target, workspace });
      } catch {}
    }

    if (response.status === 404 || response.status === 405) {
      this.sseAbort = undefined;
      this.transportMode = "ws";
      this.openSocket(token);
      return;
    }

    if (response.status === 401) {
      this.sseAbort = undefined;
      const recovered = await tryLocalHandshake();
      if (recovered && this.wantOpen) {
        this.reconnectNow();
        return;
      }
      this.setStatus({ state: "unauthorized", errorMessage: "unauthorized" });
      return;
    }

    if (response.status === 403) {
      this.sseAbort = undefined;
      this.setStatus({ state: "unauthorized", errorMessage: "forbidden" });
      return;
    }

    if (!response.ok || !response.body) {
      this.sseAbort = undefined;
      this.scheduleReconnect(`http ${response.status}`);
      return;
    }

    this.openedAt = Date.now();
    this.lastChunkAt = this.openedAt;
    this.unopenedAbnormalCloses = 0;
    this.setStatus({ state: "connected", lastEventAt: this.status.lastEventAt });
    this.resetSseIdleWatchdog(controller);

    const reader = response.body.getReader();
    const decoder = new TextDecoder();
    const parser = new SseParser();

    const pump = async (): Promise<void> => {
      if (controller.signal.aborted || this.sseAbort !== controller || !this.wantOpen) return;
      const { done, value } = await reader.read();
      if (done) return;
      this.lastChunkAt = Date.now();
      this.resetSseIdleWatchdog(controller);
      const text = decoder.decode(value, { stream: true });
      for (const msg of parser.feed(text)) {
        this.handleSseMessage(msg);
      }
      return pump();
    };

    try {
      await pump();
      const trailing = decoder.decode();
      if (trailing) {
        for (const msg of parser.feed(trailing)) {
          this.handleSseMessage(msg);
        }
      }
    } catch (err) {
      if (controller.signal.aborted || this.sseAbort !== controller || !this.wantOpen) return;
      this.clearSseIdleWatchdog();
      this.sseAbort = undefined;
      this.finishConnectionCycle(err instanceof Error ? err.message : "stream read error");
      return;
    } finally {
      try {
        reader.releaseLock();
      } catch {}
    }

    if (controller.signal.aborted || this.sseAbort !== controller || !this.wantOpen) return;
    this.clearSseIdleWatchdog();
    this.sseAbort = undefined;
    this.finishConnectionCycle("stream closed");
  }

  private handleSseMessage(message: ParsedSseMessage): void {
    if (message.isComment) {
      this.setStatus({ state: "connected", lastEventAt: Date.now() });
      return;
    }
    if (message.id) {
      this.persistLastEventId(message.id);
    }
    if (message.event === "reset") {
      try {
        const parsed = JSON.parse(message.data) as { cursor?: unknown };
        if (typeof parsed.cursor === "string" && parsed.cursor.length > 0) {
          this.persistLastEventId(parsed.cursor);
        }
      } catch {}
      this.setStatus({ state: "connected", lastEventAt: Date.now() });
      this.dispatchEvent({ type: "EventsLagged", event: "EventsLagged", skipped: 0 });
      return;
    }
    this.dispatchRawFrame(message.data);
  }

  private resetSseIdleWatchdog(controller: AbortController): void {
    this.clearSseIdleWatchdog();
    this.sseIdleHandle = setTimeout(() => {
      this.sseIdleHandle = undefined;
      if (this.sseAbort === controller && this.wantOpen) {
        this.sseAbort = undefined;
        try {
          controller.abort();
        } catch {}
        this.finishConnectionCycle("stream idle timeout");
      }
    }, SSE_IDLE_TIMEOUT_MS);
  }

  private clearSseIdleWatchdog(): void {
    if (this.sseIdleHandle) {
      clearTimeout(this.sseIdleHandle);
      this.sseIdleHandle = undefined;
    }
  }

  private finishConnectionCycle(reason: string): void {
    if (this.openedAt !== undefined && Date.now() - this.openedAt >= STABLE_CONNECTION_MS) {
      this.retryAttempt = 0;
    }
    this.openedAt = undefined;
    this.scheduleReconnect(reason);
  }

  private openSocket(token: string): void {
    const url = getBridgeWsUrl() + WS_PATH;
    this.setStatus({ state: this.retryAttempt > 0 ? "reconnecting" : "connecting" });
    try {
      const ws = new WebSocket(url, ["bearer", token]);
      this.socket = ws;
      ws.addEventListener("open", this.onOpen);
      ws.addEventListener("message", this.onMessage);
      ws.addEventListener("close", this.onClose);
      ws.addEventListener("error", this.onError);
    } catch (err) {
      this.scheduleReconnect((err as Error).message);
    }
  }

  private onOpen = (): void => {
    this.openedAt = Date.now();
    this.unopenedAbnormalCloses = 0;
    this.setStatus({ state: "connected", lastEventAt: this.status.lastEventAt });
    this.heartbeatHandle = setInterval(() => {
      if (this.socket && this.socket.readyState === WebSocket.OPEN) {
        try {
          this.socket.send(JSON.stringify({ type: "ping" }));
          this.clearPongTimeout();
          this.pongTimeoutHandle = setTimeout(() => {
            this.pongTimeoutHandle = undefined;
            if (this.socket && this.socket.readyState === WebSocket.OPEN) {
              this.closeTransports();
              this.scheduleReconnect("heartbeat timeout");
            }
          }, PONG_TIMEOUT_MS);
        } catch {}
      }
    }, HEARTBEAT_MS);
  };

  private onMessage = (ev: MessageEvent): void => {
    this.clearPongTimeout();
    if (typeof ev.data !== "string") return;
    this.dispatchRawFrame(ev.data);
  };

  private dispatchRawFrame(raw: string): void {
    const frame = parseFrame(raw);
    if (frame.kind === "ignore") return;
    if (frame.kind === "bridge-error") {
      this.setStatus({
        state: "reconnecting",
        errorMessage: frame.error,
        lastErrorAt: Date.now(),
      });
      return;
    }
    this.setStatus({ state: "connected", lastEventAt: Date.now() });
    this.dispatchEvent(frame.event);
  }

  private dispatchEvent(event: DaemonEvent): void {
    for (const handler of this.handlers) {
      try {
        handler(event);
      } catch (err) {
        console.error("[mxr/ws] event handler threw", err);
      }
    }
  }

  private onClose = (ev: CloseEvent): void => {
    this.clearHeartbeat();
    const wasOpened = this.openedAt !== undefined;
    if (this.openedAt !== undefined && Date.now() - this.openedAt >= STABLE_CONNECTION_MS) {
      this.retryAttempt = 0;
    }
    this.openedAt = undefined;
    if (ev.code === 4401 || ev.code === 1008) {
      this.setStatus({ state: "unauthorized", errorMessage: ev.reason });
      return;
    }
    if (!wasOpened && ev.code === 1006) {
      this.unopenedAbnormalCloses += 1;
      if (this.unopenedAbnormalCloses === 2) {
        void tryLocalHandshake().then((recovered) => {
          if (recovered && this.wantOpen) this.reconnectNow();
        });
      }
    } else {
      this.unopenedAbnormalCloses = 0;
    }
    this.scheduleReconnect(ev.reason || `closed (${ev.code})`);
  };

  private onError = (): void => {};

  private onOnline = (): void => {
    this.reconnectNow();
  };

  private onOffline = (): void => {
    this.setStatus({ state: "offline" });
    this.clearTimers();
    this.closeTransports();
  };

  private onFocus = (): void => {
    if (this.status.state !== "connected") this.reconnectNow();
  };

  private onVisibilityChange = (): void => {
    if (typeof document === "undefined" || document.visibilityState !== "visible") return;
    if (this.status.state !== "connected") {
      this.reconnectNow();
      return;
    }
    if (
      this.transportMode === "sse" &&
      this.lastChunkAt !== undefined &&
      Date.now() - this.lastChunkAt >= SSE_IDLE_TIMEOUT_MS
    ) {
      this.reconnectNow();
    }
  };

  private scheduleReconnect(reason?: string): void {
    if (!this.wantOpen) return;
    this.retryAttempt += 1;
    const base = Math.min(MAX_BACKOFF_MS, MIN_BACKOFF_MS * 2 ** (this.retryAttempt - 1));
    const jitter = Math.random() * 0.3 * base;
    const delay = Math.floor(base + jitter);
    this.setStatus({
      state: "reconnecting",
      errorMessage: reason,
      lastErrorAt: Date.now(),
    });
    if (this.paused) return;
    this.retryHandle = setTimeout(() => this.openTransport(), delay);
  }

  private closeTransports(): void {
    if (this.sseAbort) {
      const controller = this.sseAbort;
      this.sseAbort = undefined;
      try {
        controller.abort();
      } catch {}
    }
    if (this.socket) {
      this.socket.removeEventListener("open", this.onOpen);
      this.socket.removeEventListener("message", this.onMessage);
      this.socket.removeEventListener("close", this.onClose);
      this.socket.removeEventListener("error", this.onError);
      try {
        this.socket.close();
      } catch {}
      this.socket = undefined;
    }
  }

  private clearPongTimeout(): void {
    if (this.pongTimeoutHandle) {
      clearTimeout(this.pongTimeoutHandle);
      this.pongTimeoutHandle = undefined;
    }
  }

  private clearHeartbeat(): void {
    this.clearPongTimeout();
    if (this.heartbeatHandle) {
      clearInterval(this.heartbeatHandle);
      this.heartbeatHandle = undefined;
    }
  }

  private clearTimers(): void {
    this.clearHeartbeat();
    this.clearSseIdleWatchdog();
    if (this.retryHandle) {
      clearTimeout(this.retryHandle);
      this.retryHandle = undefined;
    }
  }

  private setStatus(next: Partial<ConnectionStatus> & Pick<ConnectionStatus, "state">): void {
    this.status = { ...this.status, ...next };
    for (const listener of this.statusListeners) {
      listener(this.status);
    }
  }
}

export type Frame =
  | { kind: "event"; event: DaemonEvent }
  | { kind: "bridge-error"; error: string }
  | { kind: "ignore" };

export function parseFrame(data: string): Frame {
  let parsed: unknown;
  try {
    parsed = JSON.parse(data);
  } catch {
    return { kind: "ignore" };
  }
  if (!parsed || typeof parsed !== "object") return { kind: "ignore" };
  const frame = parsed as Record<string, unknown>;
  const named = "type" in frame || "event" in frame;
  if (!named && typeof frame.error === "string")
    return { kind: "bridge-error", error: frame.error };
  if (!("type" in frame) && typeof frame.event === "string") frame.type = frame.event;
  if (typeof frame.type !== "string") return { kind: "ignore" };
  return { kind: "event", event: frame as DaemonEvent };
}

export const daemonEvents = new DaemonEventClient();
