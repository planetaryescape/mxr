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
import { parseWorkspaceHeader, type WorkspaceOwner } from "./workspace.js";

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
  onWorkspace?: ((workspace: WorkspaceOwner) => void) | undefined;
  fetch?: typeof globalThis.fetch | undefined;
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

/** Connects to `/api/v1/events/stream` with automatic backoff, idle watchdog, and cursor replay. */
export function subscribeBridgeEvents(options: SubscribeEventsOptions): EventSubscription {
  const controller = new AbortController();
  const fetchImpl = options.fetch ?? globalThis.fetch;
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

  let lastEventId = options.lastEventId;
  let serverRetryMs: number | undefined;

  const done = (async () => {
    let attempt = 0;
    let consecutiveUnauthorized = 0;
    try {
      while (!controller.signal.aborted) {
        const attemptController = new AbortController();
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
            forceRefresh: consecutiveUnauthorized > 0,
            signal: attemptController.signal,
          });
          const headers = new Headers({
            accept: "text/event-stream",
            "cache-control": "no-cache",
          });
          if (token) headers.set("Authorization", `Bearer ${token}`);
          if (lastEventId) headers.set("Last-Event-ID", lastEventId);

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

          if (response.status === 401) {
            const text = await response.text().catch(() => "");
            const authError = parseBridgeError(response.status, response.statusText, text, {
              headers: response.headers,
            });
            if (consecutiveUnauthorized === 0) {
              const refreshed = await options.getToken({
                forceRefresh: true,
                rejectedToken: token,
                signal: attemptController.signal,
              });
              if (refreshed && refreshed !== token) {
                consecutiveUnauthorized = 1;
                continue;
              }
            }
            options.onError?.(
              authError instanceof BridgeUnauthorizedError
                ? authError
                : new BridgeUnauthorizedError(authError.message, authError.code, authError.details),
            );
            break;
          }

          if (response.status === 403) {
            const text = await response.text().catch(() => "");
            options.onError?.(
              parseBridgeError(response.status, response.statusText, text, {
                headers: response.headers,
              }),
            );
            break;
          }

          if (!response.ok) {
            const text = await response.text().catch(() => "");
            throw parseBridgeError(response.status, response.statusText, text, {
              headers: response.headers,
            });
          }

          if (!response.body) {
            throw new MxrError("Bridge event stream returned no response body.", "empty_stream");
          }

          consecutiveUnauthorized = 0;
          openedAt = Date.now();
          options.onConnected?.();
          resetIdleTimer();

          reader = response.body.getReader();
          const decoder = new TextDecoder();
          const parser = new SseParser();

          while (!attemptController.signal.aborted) {
            const { done: streamDone, value } = await reader.read();
            if (streamDone) break;
            resetIdleTimer();
            const chunk = decoder.decode(value, { stream: true });
            for (const frame of parser.feed(chunk)) {
              if (frame.retryMs !== undefined) serverRetryMs = frame.retryMs;
              if (frame.isComment) {
                options.onHeartbeat?.();
                continue;
              }
              if (frame.id !== undefined) lastEventId = frame.id;
              const outcome = parseSseFrame(frame);
              if (outcome.kind === "reset") {
                lastEventId = outcome.cursor;
                try {
                  options.onReset?.({ cursor: outcome.cursor, reason: outcome.reason });
                  options.onEvent({ type: "EventsLagged", skipped: 0 });
                } catch (callbackError) {
                  options.onError?.(
                    callbackError instanceof Error
                      ? callbackError
                      : new Error(String(callbackError)),
                  );
                }
              } else if (outcome.kind === "error") {
                options.onError?.(outcome.error);
              } else if (outcome.kind === "event") {
                try {
                  options.onEvent(outcome.event);
                } catch (callbackError) {
                  options.onError?.(
                    callbackError instanceof Error
                      ? callbackError
                      : new Error(String(callbackError)),
                  );
                }
              }
            }
          }

          const trailing = decoder.decode();
          if (trailing) {
            for (const frame of parser.feed(trailing)) {
              if (frame.id !== undefined) lastEventId = frame.id;
              const outcome = parseSseFrame(frame);
              if (outcome.kind === "event") {
                try {
                  options.onEvent(outcome.event);
                } catch (callbackError) {
                  options.onError?.(
                    callbackError instanceof Error
                      ? callbackError
                      : new Error(String(callbackError)),
                  );
                }
              }
            }
          }
        } catch (error) {
          if (controller.signal.aborted) break;
          if (idleTimedOut) {
            options.onError?.(new BridgeTimeoutError(idleTimeoutMs, `Event stream idle timeout after ${idleTimeoutMs}ms.`));
          } else {
            options.onError?.(error instanceof Error ? error : new Error(String(error)));
          }
        } finally {
          if (idleTimer !== undefined) clearTimeout(idleTimer);
          controller.signal.removeEventListener("abort", onOuterAbort);
          if (reader) {
            await reader.cancel().catch(() => {});
            reader.releaseLock();
          }
        }

        if (controller.signal.aborted) break;
        if (openedAt !== undefined && Date.now() - openedAt >= stableConnectionMs) {
          attempt = 0;
        }
        const baseDelay =
          serverRetryMs ?? Math.min(maxBackoffMs, minBackoffMs * 2 ** Math.min(attempt, 10));
        attempt += 1;
        await sleep(withJitter(baseDelay, jitterRatio, random), controller.signal);
      }
    } finally {
      removeParentAbortListener?.();
    }
  })();

  return {
    close: () => {
      controller.abort();
      removeParentAbortListener?.();
      removeParentAbortListener = undefined;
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

      const subscription = subscribeBridgeEvents({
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
      });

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
