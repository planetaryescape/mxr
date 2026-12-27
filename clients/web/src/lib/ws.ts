import type {
  DaemonEvent,
  DaemonEventHandler,
  EventStreamStatus,
  EventSubscription,
} from "mxr-sdk";

import { mxr } from "@/api/client";
import { EventShare, type ShareMessage } from "@/lib/eventShare";
import { getBridgeBaseUrl, getToken, onTokenChange } from "@/lib/tokenStorage";
import { WorkspaceConflictError } from "@/lib/workspaceOwner";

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

const STALE_STREAM_MS = 60_000;
const LEADER_CHECK_MS = 30_000;
const LAST_EVENT_ID_STORAGE_PREFIX = "mxr.events.lastEventId:";

function safeSessionStorage(): Storage | null {
  if (typeof window === "undefined") return null;
  try {
    return window.sessionStorage ?? null;
  } catch {
    return null;
  }
}

function readCursor(target: string): string | undefined {
  try {
    return safeSessionStorage()?.getItem(LAST_EVENT_ID_STORAGE_PREFIX + target) || undefined;
  } catch {
    return undefined;
  }
}

function storeCursor(target: string, cursor: string | undefined): void {
  const storage = safeSessionStorage();
  try {
    if (cursor) storage?.setItem(LAST_EVENT_ID_STORAGE_PREFIX + target, cursor);
    else storage?.removeItem(LAST_EVENT_ID_STORAGE_PREFIX + target);
  } catch {}
}

export class DaemonEventClient {
  private stream?: EventSubscription;
  private handlers = new Set<DaemonEventHandler>();
  private statusListeners = new Set<StatusListener>();
  private status: ConnectionStatus = { state: "offline" };
  private lastActivityAt?: number;
  private wantOpen = false;
  private paused = false;
  private listenersAttached = false;
  private unsubscribeToken: (() => void) | undefined;
  private share: EventShare | undefined;
  private leaderCheck: ReturnType<typeof setInterval> | undefined;
  private keepsConnected = false;

  start(): void {
    this.wantOpen = true;
    this.unsubscribeToken?.();
    this.unsubscribeToken = onTokenChange(() => {
      if (!this.wantOpen || this.status.state === "connected") return;
      if (this.following) {
        this.share?.checkLeader({ kind: "reconnect", forgetCursor: true });
        return;
      }
      storeCursor(getBridgeBaseUrl(), undefined);
      this.closeStream();
      this.reconnectNow();
    });
    if (EventShare.supported()) this.joinShare();
    else this.open();
    if (typeof window !== "undefined" && !this.listenersAttached) {
      window.addEventListener("online", this.onOnline);
      window.addEventListener("offline", this.onOffline);
      window.addEventListener("focus", this.onFocus);
      document.addEventListener("visibilitychange", this.onVisibilityChange);
      this.listenersAttached = true;
    }
  }

  stop(): void {
    this.wantOpen = false;
    this.unsubscribeToken?.();
    this.unsubscribeToken = undefined;
    if (typeof window !== "undefined" && this.listenersAttached) {
      window.removeEventListener("online", this.onOnline);
      window.removeEventListener("offline", this.onOffline);
      window.removeEventListener("focus", this.onFocus);
      document.removeEventListener("visibilitychange", this.onVisibilityChange);
      this.listenersAttached = false;
    }
    this.closeStream();
    clearInterval(this.leaderCheck);
    this.share?.close();
    this.share = undefined;
    this.setStatus({ state: "offline" });
  }

  reconnectNow(): void {
    if (this.paused) return;
    if (this.following) this.share?.checkLeader({ kind: "reconnect" });
    else if (this.stream) this.stream.reconnect();
    else this.open();
  }

  setPaused(paused: boolean): void {
    if (this.paused === paused) return;
    this.paused = paused;
    if (paused) this.stream?.pause();
    else if (this.stream) this.stream.resume();
    else if (this.wantOpen && !this.following) this.open();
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

  private get following(): boolean {
    return this.share !== undefined && !this.share.leading;
  }

  private joinShare(): void {
    this.share?.close();
    clearInterval(this.leaderCheck);
    this.setStatus({ state: "connecting" });
    const share = new EventShare(`mxr.events:${getBridgeBaseUrl()}`, {
      onLead: () => {
        this.keepsConnected =
          this.status.state === "connected" && readCursor(getBridgeBaseUrl()) !== undefined;
        if (!this.paused) this.open();
      },
      onFollow: () => {
        this.closeStream();
        share.checkLeader();
      },
      onMessage: (message) => {
        if (this.share !== share) return;
        if (share.leading) this.answerFollower(message);
        else this.followLeader(message);
      },
    });
    this.share = share;
    this.leaderCheck = setInterval(() => {
      const quiet = Date.now() - (this.lastActivityAt ?? 0) >= STALE_STREAM_MS;
      if (document.visibilityState === "visible" && this.following && quiet) share.checkLeader();
    }, LEADER_CHECK_MS);
  }

  private answerFollower(message: ShareMessage): void {
    if (message.kind === "hello") {
      this.postStatus();
    } else if (message.kind === "reconnect") {
      this.postStatus();
      this.paused = false;
      if (message.forgetCursor) {
        storeCursor(getBridgeBaseUrl(), undefined);
        this.closeStream();
      }
      if (this.stream) {
        this.stream.resume();
        this.stream.reconnect();
      } else {
        this.open();
      }
    }
  }

  private followLeader(message: ShareMessage): void {
    if (message.kind === "status") {
      if (message.cursor) storeCursor(getBridgeBaseUrl(), message.cursor);
      if (message.status.state === "connected") this.lastActivityAt = Date.now();
      this.setStatus(message.status);
    } else if (message.kind === "cursor") {
      storeCursor(getBridgeBaseUrl(), message.cursor);
    } else if (message.kind === "heartbeat") {
      this.markActive();
    } else if (message.kind === "event") {
      this.markActive();
      this.dispatchEvent(message.event);
    }
  }

  private postStatus(): void {
    if (!this.share?.leading) return;
    this.share.post({
      kind: "status",
      status: this.status,
      cursor: readCursor(getBridgeBaseUrl()),
    });
  }

  private open(): void {
    this.closeStream();
    if (!getToken()) {
      this.setStatus({ state: "unauthorized" });
      this.postStatus();
      return;
    }
    const target = getBridgeBaseUrl();
    const isCurrent = () => this.stream === stream;
    const stream = mxr().subscribeEvents({
      lastEventId: readCursor(target),
      onCursor: (cursor) => {
        storeCursor(target, cursor);
        this.share?.post({ kind: "cursor", cursor });
      },
      onConnected: () => {
        this.lastActivityAt = Date.now();
      },
      onHeartbeat: () => {
        if (!isCurrent()) return;
        this.markActive();
        this.share?.post({ kind: "heartbeat" });
      },
      onEvent: (event) => {
        if (!isCurrent()) return;
        this.markActive();
        this.share?.post({ kind: "event", event });
        this.dispatchEvent(event);
      },
      onStatus: (status) => {
        if (!isCurrent()) return;
        this.onStreamStatus(status);
        this.postStatus();
      },
    });
    this.stream = stream;
  }

  private closeStream(): void {
    const stream = this.stream;
    this.stream = undefined;
    stream?.close();
  }

  private onStreamStatus({ state, error }: EventStreamStatus): void {
    if (this.keepsConnected && state === "connecting") return;
    this.keepsConnected = false;
    if (state === "connecting" || state === "connected") {
      this.setStatus({ state });
      return;
    }
    const failed = { errorMessage: error?.message, lastErrorAt: Date.now() };
    if (state === "reconnecting") {
      this.setStatus(error ? { state, ...failed } : { state });
      return;
    }
    this.stream = undefined;
    if (error instanceof WorkspaceConflictError) this.open();
    else this.setStatus({ state: "unauthorized", ...failed });
  }

  private markActive(): void {
    this.lastActivityAt = Date.now();
    this.setStatus({ state: "connected", lastEventAt: this.lastActivityAt });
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

  private onOnline = (): void => {
    this.reconnectNow();
  };

  private onOffline = (): void => {
    this.closeStream();
    this.setStatus({ state: "offline" });
    this.postStatus();
  };

  private onFocus = (): void => {
    if (this.status.state !== "connected") this.reconnectNow();
  };

  private onVisibilityChange = (): void => {
    if (document.visibilityState !== "visible") return;
    const stale =
      this.lastActivityAt !== undefined && Date.now() - this.lastActivityAt >= STALE_STREAM_MS;
    if (this.status.state !== "connected" || stale) this.reconnectNow();
  };

  private setStatus(next: ConnectionStatus): void {
    this.status = { ...this.status, ...next };
    for (const listener of this.statusListeners) {
      listener(this.status);
    }
  }
}

export const daemonEvents = new DaemonEventClient();
