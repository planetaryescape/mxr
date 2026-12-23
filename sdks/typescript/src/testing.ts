import {
  createMxrClient,
  type MxrClient,
  type MxrClientOptions,
} from "./client.js";
import type { DaemonEvent } from "./events.js";
import { DEFAULT_BRIDGE_URL } from "./localToken.js";
import { MIN_PROTOCOL_VERSION, PROTOCOL_VERSION } from "./protocol.js";
import { parseWorkspaceHeader, sameWorkspaceOwner, type WorkspaceOwner } from "./workspace.js";

/** Recorded HTTP request observed by {@link FakeMxrBridge}. */
export interface FakeBridgeRequest {
  readonly method: string;
  readonly path: string;
  readonly url: string;
  readonly query: URLSearchParams;
  readonly headers: Headers;
  readonly rawBody: string | undefined;
  readonly body: unknown;
}

/** Structured scripted response returned by a {@link FakeBridgeRouteHandler}. */
export interface FakeBridgeResponseSpec {
  status?: number | undefined;
  statusText?: string | undefined;
  headers?: HeadersInit | undefined;
  body?: unknown;
}

/** Handler invoked when a scripted route matches in {@link FakeMxrBridge}. */
export type FakeBridgeRouteHandler = (
  request: FakeBridgeRequest,
) =>
  | Response
  | FakeBridgeResponseSpec
  | unknown
  | Promise<Response | FakeBridgeResponseSpec | unknown>;

/** One pending request yielded by {@link FakeMxrBridge.nextRequest}. */
export interface FakeBridgeCall {
  readonly request: FakeBridgeRequest;
  reply(body?: unknown, options?: { status?: number; headers?: HeadersInit }): void;
  fail(status: number, body?: unknown, headers?: HeadersInit): void;
  respond(response: Response): void;
  networkError(message?: string): void;
}

/** Options for {@link createFakeMxrBridge}. */
export interface FakeMxrBridgeOptions {
  baseUrl?: string | undefined;
  token?: string | undefined;
  requireAuth?: boolean | undefined;
  workspace?: WorkspaceOwner | undefined;
  protocolVersion?: number | undefined;
  minProtocolVersion?: number | undefined;
  buildId?: string | undefined;
  clientOptions?: Omit<MxrClientOptions, "baseUrl" | "fetch"> | undefined;
}

/** In-process scripted fake HTTP + SSE bridge for deterministic unit tests without sockets. */
export interface FakeMxrBridge {
  readonly baseUrl: string;
  readonly client: MxrClient<true>;
  readonly fetch: typeof globalThis.fetch;
  readonly requests: readonly FakeBridgeRequest[];
  on(method: string, path: string | RegExp, handler: FakeBridgeRouteHandler): FakeMxrBridge;
  once(method: string, path: string | RegExp, handler: FakeBridgeRouteHandler): FakeMxrBridge;
  nextRequest(timeoutMs?: number): Promise<FakeBridgeCall>;
  emit(event: DaemonEvent | Record<string, unknown>, id?: string): void;
  emitReset(options?: { cursor?: string; reason?: string }): void;
  dropStreams(): void;
  rotateToken(nextToken: string): void;
  setWorkspace(workspace: WorkspaceOwner): void;
  setProtocolVersion(protocolVersion: number, minProtocolVersion?: number): void;
  reset(): void;
  close(): void;
}

interface RouteEntry {
  method: string;
  matcher: string | RegExp;
  handler: FakeBridgeRouteHandler;
  once: boolean;
}

interface PendingManualCall {
  request: FakeBridgeRequest;
  resolve: (response: Response) => void;
  reject: (error: unknown) => void;
}

interface ActiveSseStream {
  controller: ReadableStreamDefaultController<Uint8Array>;
  closed: boolean;
}

const DEFAULT_TEST_WORKSPACE: WorkspaceOwner = {
  workspace_id: "ws-test-1",
  recovery_generation: "gen-test-1",
};

function isResponseSpec(value: unknown): value is FakeBridgeResponseSpec {
  if (!value || typeof value !== "object" || value instanceof Response || Array.isArray(value)) {
    return false;
  }
  const keys = Object.keys(value);
  if (keys.length === 0) return false;
  const allowed = new Set(["status", "statusText", "headers", "body"]);
  return keys.every((key) => allowed.has(key)) && ("status" in value || "headers" in value || "statusText" in value);
}

function buildResponse(
  result: unknown,
  workspace: WorkspaceOwner,
): Response {
  if (result instanceof Response) {
    const headers = new Headers(result.headers);
    if (!headers.has("x-mxr-workspace")) {
      headers.set("x-mxr-workspace", JSON.stringify(workspace));
    }
    return new Response(result.body, {
      status: result.status,
      statusText: result.statusText,
      headers,
    });
  }

  let status = 200;
  let statusText: string | undefined;
  let headersInit: HeadersInit | undefined;
  let body: unknown = result;

  if (isResponseSpec(result)) {
    status = result.status ?? 200;
    statusText = result.statusText;
    headersInit = result.headers;
    body = result.body;
  }

  const headers = new Headers(headersInit);
  if (!headers.has("x-mxr-workspace")) {
    headers.set("x-mxr-workspace", JSON.stringify(workspace));
  }
  if (body === undefined || status === 204 || status === 205) {
    return new Response(null, { status, statusText, headers });
  }
  if (body instanceof Uint8Array) {
    if (!headers.has("content-type")) {
      headers.set("content-type", "application/octet-stream");
    }
    const copy = new Uint8Array(body.byteLength);
    copy.set(body);
    return new Response(copy.buffer, { status, statusText, headers });
  }
  if (typeof body === "string") {
    if (!headers.has("content-type")) {
      headers.set("content-type", "text/plain; charset=utf-8");
    }
    return new Response(body, { status, statusText, headers });
  }
  if (!headers.has("content-type")) {
    headers.set("content-type", "application/json");
  }
  return new Response(JSON.stringify(body), { status, statusText, headers });
}

async function readInitBody(init: RequestInit | undefined): Promise<{ rawBody?: string; body: unknown }> {
  const raw = init?.body;
  if (raw === undefined || raw === null) {
    return { rawBody: undefined, body: undefined };
  }
  let text: string;
  if (typeof raw === "string") {
    text = raw;
  } else if (raw instanceof URLSearchParams) {
    text = raw.toString();
  } else if (raw instanceof Uint8Array) {
    text = new TextDecoder().decode(raw);
  } else if (raw instanceof ArrayBuffer) {
    text = new TextDecoder().decode(raw);
  } else if (typeof Blob !== "undefined" && raw instanceof Blob) {
    text = await raw.text();
  } else {
    return { rawBody: undefined, body: raw };
  }
  try {
    return { rawBody: text, body: JSON.parse(text) };
  } catch {
    return { rawBody: text, body: text };
  }
}

function toWireEvent(event: DaemonEvent | Record<string, unknown>): Record<string, unknown> {
  const record = { ...event } as Record<string, unknown>;
  if (typeof record.event === "string") {
    return record;
  }
  if (typeof record.type === "string") {
    const eventName = record.type;
    delete record.type;
    return { ...record, event: eventName };
  }
  return record;
}

/**
 * Creates an in-process fake mxr HTTP and SSE bridge paired with a ready-to-use {@link MxrClient}.
 * Runs completely in memory with zero sockets and zero `node:*` imports.
 */
export function createFakeMxrBridge(options: FakeMxrBridgeOptions = {}): FakeMxrBridge {
  const baseUrl = (options.baseUrl ?? DEFAULT_BRIDGE_URL).replace(/\/+$/, "");
  const requireAuth = options.requireAuth ?? true;
  const encoder = new TextEncoder();

  let activeToken = options.token ?? "fake-test-token";
  let activeWorkspace: WorkspaceOwner = options.workspace ?? { ...DEFAULT_TEST_WORKSPACE };
  let protocolVersion = options.protocolVersion ?? PROTOCOL_VERSION;
  let minProtocolVersion = options.minProtocolVersion ?? MIN_PROTOCOL_VERSION;
  const buildId = options.buildId ?? "test-build";

  const routes: RouteEntry[] = [];
  const recorded: FakeBridgeRequest[] = [];
  const streams = new Set<ActiveSseStream>();
  const pendingCalls: PendingManualCall[] = [];
  const waiters: Array<(call: FakeBridgeCall) => void> = [];
  let eventSequence = 0;

  function makeCallHandle(pending: PendingManualCall): FakeBridgeCall {
    let settled = false;
    const finish = (response: Response) => {
      if (settled) return;
      settled = true;
      pending.resolve(response);
    };
    const failWith = (error: unknown) => {
      if (settled) return;
      settled = true;
      pending.reject(error);
    };
    return {
      request: pending.request,
      reply(body, replyOptions) {
        finish(
          buildResponse(
            {
              status: replyOptions?.status ?? 200,
              headers: replyOptions?.headers,
              body,
            },
            activeWorkspace,
          ),
        );
      },
      fail(status, body, headers) {
        finish(buildResponse({ status, headers, body }, activeWorkspace));
      },
      respond(response) {
        finish(response);
      },
      networkError(message = "Simulated network failure") {
        failWith(new TypeError(message));
      },
    };
  }

  function matchRoute(method: string, path: string): RouteEntry | undefined {
    for (let index = 0; index < routes.length; index += 1) {
      const entry = routes[index];
      if (!entry) continue;
      const methodMatches = entry.method === "*" || entry.method === method;
      const pathMatches =
        typeof entry.matcher === "string"
          ? entry.matcher === path
          : entry.matcher.test(path);
      if (methodMatches && pathMatches) {
        if (entry.once) {
          routes.splice(index, 1);
        }
        return entry;
      }
    }
    return undefined;
  }

  function openEventStream(signal: AbortSignal | null | undefined): Response {
    let streamHandle: ActiveSseStream | undefined;
    const body = new ReadableStream<Uint8Array>({
      start(controller) {
        streamHandle = { controller, closed: false };
        streams.add(streamHandle);
        controller.enqueue(encoder.encode(": connected\n\n"));
        const onAbort = () => {
          if (!streamHandle || streamHandle.closed) return;
          streamHandle.closed = true;
          streams.delete(streamHandle);
          try {
            controller.close();
          } catch {
            return;
          }
        };
        if (signal?.aborted) {
          onAbort();
        } else {
          signal?.addEventListener("abort", onAbort, { once: true });
        }
      },
      cancel() {
        if (streamHandle) {
          streamHandle.closed = true;
          streams.delete(streamHandle);
        }
      },
    });
    return new Response(body, {
      status: 200,
      headers: {
        "content-type": "text/event-stream",
        "cache-control": "no-cache",
        "x-mxr-workspace": JSON.stringify(activeWorkspace),
      },
    });
  }

  const fakeFetch: typeof globalThis.fetch = async (input, init) => {
    const rawUrl =
      typeof input === "string"
        ? input
        : input instanceof URL
          ? input.href
          : input.url;
    const parsedUrl = new URL(rawUrl);
    const method = (init?.method ?? (input instanceof Request ? input.method : "GET")).toUpperCase();
    const headers = new Headers(init?.headers ?? (input instanceof Request ? input.headers : undefined));
    const signal = init?.signal ?? (input instanceof Request ? input.signal : undefined);

    if (signal?.aborted) {
      throw signal.reason ?? new DOMException("The operation was aborted.", "AbortError");
    }

    const { rawBody, body } = await readInitBody(init);
    const request: FakeBridgeRequest = {
      method,
      path: parsedUrl.pathname,
      url: parsedUrl.href,
      query: parsedUrl.searchParams,
      headers,
      rawBody,
      body,
    };
    recorded.push(request);

    const scripted = matchRoute(method, parsedUrl.pathname);
    if (scripted) {
      const outcome = await scripted.handler(request);
      return buildResponse(outcome, activeWorkspace);
    }

    if (method === "GET" && parsedUrl.pathname === "/api/v1/health") {
      return buildResponse(
        {
          status: "ok",
          service: "mxr-bridge",
          protocol_version: protocolVersion,
          min_protocol_version: minProtocolVersion,
          build_id: buildId,
        },
        activeWorkspace,
      );
    }

    if (method === "GET" && parsedUrl.pathname === "/api/v1/auth/local-token") {
      return buildResponse({ token: activeToken }, activeWorkspace);
    }

    if (requireAuth) {
      const auth = headers.get("authorization");
      if (auth !== `Bearer ${activeToken}`) {
        return buildResponse(
          {
            status: 401,
            body: { error: "Unauthorized", code: "unauthorized" },
          },
          activeWorkspace,
        );
      }
    }

    const sentWorkspace = headers.get("x-mxr-workspace");
    if (sentWorkspace !== null) {
      const parsed = parseWorkspaceHeader(sentWorkspace);
      if (!parsed.ok || (parsed.workspace && !sameWorkspaceOwner(parsed.workspace, activeWorkspace))) {
        return buildResponse(
          {
            status: 409,
            body: { error: "Selected workspace changed.", code: "workspace_conflict" },
          },
          activeWorkspace,
        );
      }
    }

    if (method === "GET" && parsedUrl.pathname === "/api/v1/mail/archive-operations/workspace") {
      return buildResponse({ kind: "ArchiveWorkspace", workspace: activeWorkspace }, activeWorkspace);
    }

    if (method === "GET" && parsedUrl.pathname === "/api/v1/events/stream") {
      return openEventStream(signal);
    }

    const waiter = waiters.shift();
    if (waiter) {
      return await new Promise<Response>((resolve, reject) => {
        const pending: PendingManualCall = { request, resolve, reject };
        signal?.addEventListener(
          "abort",
          () => reject(signal.reason ?? new DOMException("The operation was aborted.", "AbortError")),
          { once: true },
        );
        waiter(makeCallHandle(pending));
      });
    }

    return await new Promise<Response>((resolve, reject) => {
      const pending: PendingManualCall = { request, resolve, reject };
      pendingCalls.push(pending);
      signal?.addEventListener(
        "abort",
        () => {
          const idx = pendingCalls.indexOf(pending);
          if (idx >= 0) pendingCalls.splice(idx, 1);
          reject(signal.reason ?? new DOMException("The operation was aborted.", "AbortError"));
        },
        { once: true },
      );
    });
  };

  const client = createMxrClient({
    ...options.clientOptions,
    baseUrl,
    fetch: fakeFetch,
    workspace: options.clientOptions?.workspace ?? activeWorkspace,
  }) as MxrClient<true>;

  const api: FakeMxrBridge = {
    baseUrl,
    client,
    fetch: fakeFetch,
    requests: recorded,
    on(method, path, handler) {
      routes.push({ method: method.toUpperCase(), matcher: path, handler, once: false });
      return api;
    },
    once(method, path, handler) {
      routes.push({ method: method.toUpperCase(), matcher: path, handler, once: true });
      return api;
    },
    nextRequest(timeoutMs = 5_000) {
      const existing = pendingCalls.shift();
      if (existing) {
        return Promise.resolve(makeCallHandle(existing));
      }
      return new Promise<FakeBridgeCall>((resolve, reject) => {
        const timer =
          timeoutMs > 0
            ? setTimeout(() => {
                const idx = waiters.indexOf(onCall);
                if (idx >= 0) waiters.splice(idx, 1);
                reject(new Error(`Timed out waiting for request after ${timeoutMs}ms.`));
              }, timeoutMs)
            : undefined;
        const onCall = (call: FakeBridgeCall) => {
          if (timer !== undefined) clearTimeout(timer);
          resolve(call);
        };
        waiters.push(onCall);
      });
    },
    emit(event, id) {
      eventSequence += 1;
      const cursor = id ?? `test:${eventSequence}`;
      const frame = `id: ${cursor}\nevent: daemon\ndata: ${JSON.stringify(toWireEvent(event))}\n\n`;
      const encoded = encoder.encode(frame);
      for (const stream of [...streams]) {
        if (stream.closed) continue;
        try {
          stream.controller.enqueue(encoded);
        } catch {
          stream.closed = true;
          streams.delete(stream);
        }
      }
    },
    emitReset(resetOptions = {}) {
      eventSequence += 1;
      const cursor = resetOptions.cursor ?? `test:${eventSequence}`;
      const payload = {
        cursor,
        reason: resetOptions.reason ?? "lagged",
      };
      const frame = `id: ${cursor}\nevent: reset\ndata: ${JSON.stringify(payload)}\n\n`;
      const encoded = encoder.encode(frame);
      for (const stream of [...streams]) {
        if (stream.closed) continue;
        try {
          stream.controller.enqueue(encoded);
        } catch {
          stream.closed = true;
          streams.delete(stream);
        }
      }
    },
    dropStreams() {
      for (const stream of [...streams]) {
        if (stream.closed) continue;
        stream.closed = true;
        streams.delete(stream);
        try {
          stream.controller.close();
        } catch {
          continue;
        }
      }
    },
    rotateToken(nextToken) {
      activeToken = nextToken;
    },
    setWorkspace(workspace) {
      activeWorkspace = workspace;
    },
    setProtocolVersion(nextVersion, nextMinVersion = nextVersion) {
      protocolVersion = nextVersion;
      minProtocolVersion = nextMinVersion;
    },
    reset() {
      routes.length = 0;
      recorded.length = 0;
      while (pendingCalls.length > 0) {
        const pending = pendingCalls.shift();
        pending?.reject(new Error("FakeMxrBridge was reset."));
      }
      api.dropStreams();
    },
    close() {
      api.reset();
    },
  };

  return api;
}
