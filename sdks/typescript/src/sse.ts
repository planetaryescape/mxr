import {
  BridgeNetworkError,
  BridgeTimeoutError,
  BridgeUnauthorizedError,
  MxrError,
  parseBridgeError,
  parseJsonObject,
} from "./errors.js";
import { normalizeDaemonEvent, type DaemonEvent, type DaemonEventHandler } from "./events.js";
import type { BridgeCredentials } from "./localToken.js";
import { PROTOCOL_VERSION } from "./protocol.js";
import { parseWorkspaceHeader, type WorkspaceOwner, type WorkspaceTracker } from "./workspace.js";

/** Single decoded Server-Sent Events frame produced by {@link SseParser}. */
export interface ParsedSseMessage {
  id?: string;
  event: string;
  data: string;
  isComment: boolean;
  retryMs?: number;
}

/** Incremental WHATWG-compliant SSE stream parser supporting BOM stripping and chunk-split CRLF boundaries. */
export class SseParser {
  private buffer = "";
  private eventType = "message";
  private eventId: string | undefined;
  private dataLines: string[] = [];
  private retryMs: number | undefined;
  private seenFirstChunk = false;
  private pendingCr = false;

  feed(chunk: string): ParsedSseMessage[] {
    const out: ParsedSseMessage[] = [];
    let input = chunk;
    if (!this.seenFirstChunk) {
      this.seenFirstChunk = true;
      if (input.startsWith("\uFEFF")) {
        input = input.slice(1);
      }
    }
    if (this.pendingCr) {
      this.pendingCr = false;
      if (input.startsWith("\n")) {
        input = input.slice(1);
      }
    }
    if (input.endsWith("\r")) {
      this.pendingCr = true;
      input = `${input.slice(0, -1)}\n`;
    }
    this.buffer += input.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
    let newlineIndex = this.buffer.indexOf("\n");
    while (newlineIndex !== -1) {
      const line = this.buffer.slice(0, newlineIndex);
      this.buffer = this.buffer.slice(newlineIndex + 1);
      if (line === "") {
        if (this.dataLines.length > 0) {
          out.push({
            id: this.eventId,
            event: this.eventType,
            data: this.dataLines.join("\n"),
            isComment: false,
            retryMs: this.retryMs,
          });
        }
        this.eventType = "message";
        this.eventId = undefined;
        this.dataLines = [];
        this.retryMs = undefined;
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
        } else if (field === "retry" && /^\d+$/.test(value)) {
          const parsed = Number.parseInt(value, 10);
          if (Number.isSafeInteger(parsed) && parsed >= 0) {
            this.retryMs = parsed;
          }
        }
      }
      newlineIndex = this.buffer.indexOf("\n");
    }
    return out;
  }
}

/** State of an event stream. `error` says why it dropped or ended. */
export interface EventStreamStatus {
  state: "connecting" | "connected" | "reconnecting" | "closed";
  error?: Error | undefined;
}

/** Low-level options for {@link subscribeBridgeEvents}. Prefer `client.subscribeEvents()` for typical usage. */
export interface SubscribeEventsOptions {
  baseUrl: string;
  getToken: (context?: {
    forceRefresh?: boolean;
    rejectedToken?: string;
    signal?: AbortSignal;
  }) => Promise<string | undefined>;
  onEvent: DaemonEventHandler;
  onError?: ((error: Error) => void) | undefined;
  onConnected?: (() => void) | undefined;
  onHeartbeat?: (() => void) | undefined;
  onReset?: ((reset: { cursor?: string; reason?: string }) => void) | undefined;
  /** Called when the stream connects, drops, retries or ends. */
  onStatus?: ((status: EventStreamStatus) => void) | undefined;
  /** Called when the replay cursor moves. Store it and pass it back as `lastEventId` to resume. */
  onCursor?: ((cursor: string | undefined) => void) | undefined;
  onWorkspace?: ((workspace: WorkspaceOwner) => void) | undefined;
  /** Reconnects without the old cursor when the mailbox changes. */
  tracker?: WorkspaceTracker | undefined;
  /** Workspace sent as `X-Mxr-Workspace`. The stream ends with an error when the daemon no longer serves it. */
  workspace?: (() => WorkspaceOwner | undefined) | undefined;
  /** Runs before each connection and each batch of events. A rejection ends the stream with that error. */
  guard?: (() => void | Promise<void>) | undefined;
  fetch?: typeof globalThis.fetch | undefined;
  /** WebSocket used when a daemon does not serve the event stream (defaults to `globalThis.WebSocket`). */
  WebSocket?: typeof globalThis.WebSocket | undefined;
  credentials?: BridgeCredentials | undefined;
  signal?: AbortSignal | undefined;
  lastEventId?: string | undefined;
  minBackoffMs?: number | undefined;
  maxBackoffMs?: number | undefined;
  stableConnectionMs?: number | undefined;
  idleTimeoutMs?: number | undefined;
  jitterRatio?: number | undefined;
  random?: (() => number) | undefined;
}

/** Handle returned by `client.subscribeEvents()` and {@link subscribeBridgeEvents}. */
export interface EventSubscription {
  /** Aborts the SSE stream and stops reconnection attempts. */
  close: () => void;
  /** Drops the current connection and connects again now. `resume: false` also forgets the replay cursor. */
  reconnect: (options?: { resume?: boolean }) => void;
  /** Stops reconnection attempts. A stream that is connected stays open. */
  pause: () => void;
  /** Allows reconnection attempts again, and connects now if the stream is down. */
  resume: () => void;
  /** Resolves once the stream has closed cleanly and all resources are released. */
  readonly done: Promise<void>;
}

type FrameOutcome =
  | { kind: "event"; event: DaemonEvent }
  | { kind: "reset"; cursor?: string; reason?: string }
  | { kind: "error"; error: Error }
  | { kind: "ignore" };

function parseSseFrame(message: ParsedSseMessage): FrameOutcome {
  if (message.isComment || !message.data) return { kind: "ignore" };
  const parsed = parseJsonObject(message.data);
  if (!parsed) {
    return {
      kind: "error",
      error: new MxrError("Bridge event stream sent malformed JSON.", "invalid_event_frame"),
    };
  }
  if (message.event === "reset") {
    const cursor =
      typeof parsed.cursor === "string" && parsed.cursor.trim().length > 0
        ? parsed.cursor.trim()
        : undefined;
    const reason =
      typeof parsed.reason === "string" && parsed.reason.trim().length > 0
        ? parsed.reason.trim()
        : undefined;
    return { kind: "reset", cursor, reason };
  }
  if (
    typeof parsed.error === "string" &&
    typeof parsed.event !== "string" &&
    typeof parsed.type !== "string"
  ) {
    return {
      kind: "error",
      error: new MxrError(parsed.error, "stream_error"),
    };
  }
  const event = normalizeDaemonEvent(parsed);
  if (!event) return { kind: "ignore" };
  return { kind: "event", event };
}

function sleep(ms: number, signal: AbortSignal): Promise<void> {
  if (signal.aborted || ms <= 0) return Promise.resolve();
  return new Promise((resolve) => {
    const onAbort = () => {
      clearTimeout(timer);
      resolve();
    };
    const timer = setTimeout(() => {
      signal.removeEventListener("abort", onAbort);
      resolve();
    }, ms);
    signal.addEventListener("abort", onAbort, { once: true });
  });
}

function withJitter(baseDelayMs: number, jitterRatio: number, random: () => number): number {
  if (jitterRatio <= 0) return baseDelayMs;
  return Math.round(baseDelayMs * (1 + random() * jitterRatio));
}

const SOCKET_HEARTBEAT_MS = 25_000;
const SOCKET_PONG_TIMEOUT_MS = 10_000;

class SocketNeverOpenedError extends BridgeNetworkError {}

interface SocketOptions {
  WebSocket: typeof globalThis.WebSocket;
  url: string;
  token: string | undefined;
  signal: AbortSignal;
  onOpen: () => void;
  onMessage: (data: string) => Promise<void>;
}

function runSocket(options: SocketOptions): Promise<void> {
  return new Promise((resolve, reject) => {
    const socket = new options.WebSocket(
      options.url,
      options.token ? ["bearer", options.token] : undefined,
    );
    let opened = false;
    let delivered = Promise.resolve();
    let heartbeat: ReturnType<typeof setInterval> | undefined;
    let pongTimer: ReturnType<typeof setTimeout> | undefined;
    const finish = (error?: Error) => {
      clearInterval(heartbeat);
      clearTimeout(pongTimer);
      options.signal.removeEventListener("abort", onAbort);
      socket.removeEventListener("open", onOpen);
      socket.removeEventListener("message", onMessage);
      socket.removeEventListener("close", onClose);
      try {
        socket.close();
      } catch {}
      if (error) reject(error);
      else resolve();
    };
    const onAbort = () => finish();
    const onOpen = () => {
      opened = true;
      options.onOpen();
      heartbeat = setInterval(() => {
        socket.send(JSON.stringify({ type: "ping" }));
        clearTimeout(pongTimer);
        pongTimer = setTimeout(
          () => finish(new BridgeTimeoutError(SOCKET_PONG_TIMEOUT_MS)),
          SOCKET_PONG_TIMEOUT_MS,
        );
      }, SOCKET_HEARTBEAT_MS);
    };
    const onMessage = (event: MessageEvent) => {
      clearTimeout(pongTimer);
      const { data } = event;
      if (typeof data !== "string") return;
      delivered = delivered.then(() => options.onMessage(data)).catch(finish);
    };
    const onClose = (event: CloseEvent) => {
      if (event.code === 4401 || event.code === 1008) {
        finish(
          new StreamEndedError(new BridgeUnauthorizedError(event.reason || "Unauthorized")),
        );
        return;
      }
      const message = event.reason || `Event socket closed (${event.code}).`;
      finish(
        opened || event.code !== 1006
          ? new BridgeNetworkError(message)
          : new SocketNeverOpenedError(message),
      );
    };
    if (options.signal.aborted) {
      finish();
      return;
    }
    options.signal.addEventListener("abort", onAbort, { once: true });
    socket.addEventListener("open", onOpen);
    socket.addEventListener("message", onMessage);
    socket.addEventListener("close", onClose);
  });
}

class StreamEndedError extends Error {
  constructor(readonly reason: Error) {
    super(reason.message);
  }
}

function toError(error: unknown): Error {
  return error instanceof Error ? error : new Error(String(error));
}

/** Connects to `/api/v1/events/stream` with automatic backoff, idle watchdog, and cursor replay. */
export function subscribeBridgeEvents(options: SubscribeEventsOptions): EventSubscription {
  return openEventStream(options);
}

function openEventStream(
  options: SubscribeEventsOptions,
  onEnded?: (error: Error) => void,
): EventSubscription {
  const controller = new AbortController();
  const fetchImpl: typeof globalThis.fetch =
    options.fetch ?? ((input, init) => globalThis.fetch(input, init));
  const base = options.baseUrl.replace(/\/+$/, "");
  const minBackoffMs = options.minBackoffMs ?? 250;
  const maxBackoffMs = options.maxBackoffMs ?? 30_000;
  const stableConnectionMs = options.stableConnectionMs ?? 5_000;
  const idleTimeoutMs = options.idleTimeoutMs ?? 60_000;
  const jitterRatio = options.jitterRatio ?? 0.3;
  const random = options.random ?? Math.random;

  let removeParentAbortListener: (() => void) | undefined;
  if (options.signal) {
    if (options.signal.aborted) {
      controller.abort(options.signal.reason);
    } else {
      const onParentAbort = () => controller.abort(options.signal?.reason);
      options.signal.addEventListener("abort", onParentAbort, { once: true });
      removeParentAbortListener = () => options.signal?.removeEventListener("abort", onParentAbort);
    }
  }

  const checkGuard = async () => {
    try {
      await options.guard?.();
    } catch (error) {
      throw new StreamEndedError(toError(error));
    }
  };

  let lastEventId = options.lastEventId;
  let serverRetryMs: number | undefined;
  let attempt = 0;
  let paused = false;
  let connected = false;
  let restart = false;
  let useSocket = false;
  let unopenedSockets = 0;
  let current: AbortController | undefined;
  let wake: (() => void) | undefined;

  const setCursor = (cursor: string | undefined) => {
    if (cursor === lastEventId) return;
    lastEventId = cursor;
    options.onCursor?.(cursor);
  };

  const waitToRetry = async (delayMs: number) => {
    if (restart || controller.signal.aborted) return;
    const waiting = new AbortController();
    wake = () => waiting.abort();
    await sleep(delayMs, waiting.signal);
    while (paused && !restart && !controller.signal.aborted) {
      await new Promise<void>((resolve) => {
        wake = resolve;
      });
    }
    wake = undefined;
  };

  const deliver = (event: DaemonEvent) => {
    try {
      options.onEvent(event);
    } catch (callbackError) {
      options.onError?.(toError(callbackError));
    }
  };

  const reconnect = ({ resume = true }: { resume?: boolean } = {}) => {
    if (!resume) {
      setCursor(undefined);
      useSocket = false;
    }
    if (paused) return;
    attempt = 0;
    restart = true;
    current?.abort();
    wake?.();
  };

  const stopTracking = options.tracker?.subscribe(() => reconnect({ resume: false }));
  const stopWaiting = () => wake?.();
  controller.signal.addEventListener("abort", stopWaiting, { once: true });

  const done = (async () => {
    let consecutiveUnauthorized = 0;
    let endedBy: Error | undefined;
    await Promise.resolve();
    try {
      while (!controller.signal.aborted) {
        const attemptController = new AbortController();
        current = attemptController;
        restart = false;
        let failure: Error | undefined;
        options.onStatus?.({ state: attempt > 0 ? "reconnecting" : "connecting" });
        const onOuterAbort = () => attemptController.abort(controller.signal.reason);
        controller.signal.addEventListener("abort", onOuterAbort, { once: true });

        let idleTimer: ReturnType<typeof setTimeout> | undefined;
        let idleTimedOut = false;
        const resetIdleTimer = () => {
          if (idleTimer !== undefined) clearTimeout(idleTimer);
          if (idleTimeoutMs > 0) {
            idleTimer = setTimeout(() => {
              idleTimedOut = true;
              attemptController.abort(new BridgeTimeoutError(idleTimeoutMs));
            }, idleTimeoutMs);
          }
        };

        let openedAt: number | undefined;
        let reader: ReadableStreamDefaultReader<Uint8Array> | undefined;

        try {
          resetIdleTimer();
          const token = await options.getToken({
            forceRefresh: consecutiveUnauthorized > 0 || unopenedSockets >= 2,
            signal: attemptController.signal,
          });
          if (useSocket) {
            const WebSocketImpl = options.WebSocket ?? globalThis.WebSocket;
            if (unopenedSockets >= 2) unopenedSockets = 0;
            await checkGuard();
            clearTimeout(idleTimer);
            await runSocket({
              WebSocket: WebSocketImpl,
              url: `${base.replace(/^http/, "ws")}/api/v1/events`,
              token,
              signal: attemptController.signal,
              onOpen: () => {
                unopenedSockets = 0;
                openedAt = Date.now();
                connected = true;
                options.onStatus?.({ state: "connected" });
                options.onConnected?.();
              },
              onMessage: async (data) => {
                await checkGuard();
                if (attemptController.signal.aborted) return;
                const outcome = parseSseFrame({ data, event: "message", isComment: false });
                if (outcome.kind === "error") {
                  options.onError?.(outcome.error);
                } else if (outcome.kind === "event") {
                  if (outcome.event.type === "Unknown" && outcome.event.event === "pong") {
                    options.onHeartbeat?.();
                  } else {
                    deliver(outcome.event);
                  }
                }
              },
            });
            continue;
          }
          const headers = new Headers({
            accept: "text/event-stream",
            "cache-control": "no-cache",
            "x-mxr-protocol": String(PROTOCOL_VERSION),
          });
          if (token) headers.set("Authorization", `Bearer ${token}`);
          if (lastEventId) headers.set("Last-Event-ID", lastEventId);
          const workspace = options.workspace?.();
          if (workspace) headers.set("x-mxr-workspace", JSON.stringify(workspace));
          await checkGuard();
          if (controller.signal.aborted) break;

          let response: Response;
          try {
            response = await fetchImpl(`${base}/api/v1/events/stream`, {
              method: "GET",
              headers,
              cache: "no-store",
              signal: attemptController.signal,
              credentials: options.credentials,
            });
          } catch (error) {
            if (controller.signal.aborted) break;
            if (idleTimedOut) {
              throw new BridgeTimeoutError(
                idleTimeoutMs,
                `Event stream idle timeout after ${idleTimeoutMs}ms.`,
                { cause: error },
              );
            }
            throw new BridgeNetworkError("Could not connect to the mxr event stream.", {
              cause: error,
            });
          }

          if (options.onWorkspace) {
            const wsHeader = parseWorkspaceHeader(response.headers.get("x-mxr-workspace"));
            if (!wsHeader.ok) {
              await response.body?.cancel().catch(() => {});
              throw new MxrError("Bridge returned an invalid x-mxr-workspace header.", "invalid_workspace_header");
            }
            if (wsHeader.workspace) {
              options.onWorkspace(wsHeader.workspace);
            }
          }
          if (attemptController.signal.aborted) {
            await response.body?.cancel().catch(() => {});
            continue;
          }

          if (
            (response.status === 404 || response.status === 405) &&
            (options.WebSocket ?? globalThis.WebSocket)
          ) {
            await response.body?.cancel().catch(() => {});
            useSocket = true;
            restart = true;
            continue;
          }

          if (response.status === 401) {
            const text = await response.text().catch(() => "");
            const authError = parseBridgeError(response.status, response.statusText, text, {
              headers: response.headers,
            });
            if (consecutiveUnauthorized < 2) {
              const refreshed = await options.getToken({
                forceRefresh: true,
                rejectedToken: token,
                signal: attemptController.signal,
              });
              if (refreshed && refreshed !== token) {
                consecutiveUnauthorized += 1;
                restart = true;
                continue;
              }
            }
            endedBy =
              authError instanceof BridgeUnauthorizedError
                ? authError
                : new BridgeUnauthorizedError(authError.message, authError.code, authError.details);
            options.onError?.(endedBy);
            break;
          }

          if (response.status === 403) {
            const text = await response.text().catch(() => "");
            endedBy = parseBridgeError(response.status, response.statusText, text, {
              headers: response.headers,
            });
            options.onError?.(endedBy);
            break;
          }

          if (!response.ok) {
            const text = await response.text().catch(() => "");
            const failure = parseBridgeError(response.status, response.statusText, text, {
              headers: response.headers,
            });
            if (failure.code === "workspace_conflict") throw new StreamEndedError(failure);
            throw failure;
          }

          if (!response.body) {
            throw new MxrError("Bridge event stream returned no response body.", "empty_stream");
          }

          consecutiveUnauthorized = 0;
          openedAt = Date.now();
          connected = true;
          options.onStatus?.({ state: "connected" });
          options.onConnected?.();
          resetIdleTimer();

          const openReader = response.body.getReader();
          reader = openReader;
          attemptController.signal.addEventListener(
            "abort",
            () => void openReader.cancel().catch(() => {}),
            { once: true },
          );
          const decoder = new TextDecoder();
          const parser = new SseParser();

          while (!attemptController.signal.aborted) {
            const { done: streamDone, value } = await openReader.read();
            if (streamDone) break;
            resetIdleTimer();
            await checkGuard();
            if (attemptController.signal.aborted) break;
            const chunk = decoder.decode(value, { stream: true });
            for (const frame of parser.feed(chunk)) {
              if (frame.retryMs !== undefined) serverRetryMs = frame.retryMs;
              if (frame.isComment) {
                options.onHeartbeat?.();
                continue;
              }
              const outcome = parseSseFrame(frame);
              if (outcome.kind === "reset") {
                setCursor(outcome.cursor);
                try {
                  options.onReset?.({ cursor: outcome.cursor, reason: outcome.reason });
                } catch (callbackError) {
                  options.onError?.(toError(callbackError));
                }
                deliver({ type: "EventsLagged", skipped: 0 });
                continue;
              }
              if (frame.id !== undefined) setCursor(frame.id || undefined);
              if (attemptController.signal.aborted) break;
              if (outcome.kind === "error") {
                options.onError?.(outcome.error);
              } else if (outcome.kind === "event") {
                deliver(outcome.event);
              }
            }
          }

          if (idleTimedOut) throw new BridgeTimeoutError(idleTimeoutMs);
          if (attemptController.signal.aborted) continue;
          const trailing = decoder.decode();
          if (trailing) {
            for (const frame of parser.feed(trailing)) {
              if (frame.id !== undefined) setCursor(frame.id || undefined);
              const outcome = parseSseFrame(frame);
              if (outcome.kind === "event") {
                deliver(outcome.event);
              }
            }
          }
        } catch (error) {
          if (controller.signal.aborted) break;
          if (restart) continue;
          if (error instanceof StreamEndedError) {
            endedBy = error.reason;
            onEnded?.(error.reason);
            options.onError?.(error.reason);
            break;
          }
          if (error instanceof SocketNeverOpenedError) unopenedSockets += 1;
          failure = idleTimedOut
            ? new BridgeTimeoutError(
                idleTimeoutMs,
                `Event stream idle timeout after ${idleTimeoutMs}ms.`,
              )
            : toError(error);
          options.onError?.(failure);
        } finally {
          if (idleTimer !== undefined) clearTimeout(idleTimer);
          controller.signal.removeEventListener("abort", onOuterAbort);
          if (reader) {
            await reader.cancel().catch(() => {});
            reader.releaseLock();
          }
          connected = false;
          current = undefined;
        }

        if (controller.signal.aborted) break;
        if (restart) continue;
        options.onStatus?.({ state: "reconnecting", error: failure });
        if (openedAt !== undefined && Date.now() - openedAt >= stableConnectionMs) {
          attempt = 0;
        }
        const baseDelay =
          serverRetryMs ?? Math.min(maxBackoffMs, minBackoffMs * 2 ** Math.min(attempt, 10));
        attempt += 1;
        await waitToRetry(withJitter(baseDelay, jitterRatio, random));
      }
    } finally {
      stopTracking?.();
      removeParentAbortListener?.();
      options.onStatus?.({ state: "closed", error: endedBy });
    }
  })();

  return {
    close: () => {
      controller.abort();
      removeParentAbortListener?.();
      removeParentAbortListener = undefined;
    },
    reconnect,
    pause: () => {
      paused = true;
    },
    resume: () => {
      if (!paused) return;
      paused = false;
      if (!connected) reconnect();
    },
    done,
  };
}

/** Low-level options for {@link streamBridgeEvents}. Prefer `client.events()` for typical usage. */
export type StreamEventsOptions = Omit<SubscribeEventsOptions, "onEvent">;

/** Connects to `/api/v1/events/stream` and yields decoded {@link DaemonEvent} frames as an `AsyncIterable`. */
export function streamBridgeEvents(options: StreamEventsOptions): AsyncIterable<DaemonEvent> {
  return {
    [Symbol.asyncIterator](): AsyncIterator<DaemonEvent> {
      const queue: DaemonEvent[] = [];
      const waiters: Array<(result: IteratorResult<DaemonEvent>) => void> = [];
      let finished = false;
      let fatalError: Error | undefined;

      const flush = () => {
        while (waiters.length > 0 && (queue.length > 0 || finished)) {
          const resolve = waiters.shift()!;
          if (queue.length > 0) {
            resolve({ value: queue.shift()!, done: false });
          } else {
            resolve({ value: undefined, done: true });
          }
        }
      };

      const subscription = openEventStream(
        {
          ...options,
          onEvent(event) {
            if (finished) return;
            queue.push(event);
            flush();
          },
          onError(error) {
            options.onError?.(error);
            if (
              error instanceof BridgeUnauthorizedError ||
              (error instanceof MxrError && error.code === "invalid_workspace_header")
            ) {
              fatalError = error;
            }
          },
        },
        (error) => {
          fatalError = error;
        },
      );

      void subscription.done.then(() => {
        finished = true;
        flush();
      });

      return {
        async next(): Promise<IteratorResult<DaemonEvent>> {
          if (queue.length > 0) {
            return { value: queue.shift()!, done: false };
          }
          if (finished) {
            if (fatalError) {
              const err = fatalError;
              fatalError = undefined;
              throw err;
            }
            return { value: undefined, done: true };
          }
          return await new Promise<IteratorResult<DaemonEvent>>((resolve, reject) => {
            waiters.push((result) => {
              if (result.done && fatalError) {
                const err = fatalError;
                fatalError = undefined;
                reject(err);
              } else {
                resolve(result);
              }
            });
          });
        },
        async return(): Promise<IteratorResult<DaemonEvent>> {
          finished = true;
          subscription.close();
          await subscription.done;
          flush();
          return { value: undefined, done: true };
        },
        async throw(reason?: unknown): Promise<IteratorResult<DaemonEvent>> {
          finished = true;
          subscription.close();
          await subscription.done;
          flush();
          throw reason;
        },
      };
    },
  };
}
