import assert from "node:assert/strict";
import { test } from "node:test";

import {
  BridgeNetworkError,
  BridgeRequestError,
  BridgeTimeoutError,
  BridgeUnauthorizedError,
  MxrError,
  SseParser,
  WorkspaceConflictError,
  createMxrClient,
  expectReply,
  fetchLocalToken,
  isBridgeNetworkError,
  isBridgeRequestError,
  isBridgeTimeoutError,
  isBridgeUnauthorizedError,
  isMxrError,
  isWorkspaceConflictError,
  normalizeDaemonEvent,
  parseBridgeError,
  parseRetryAfterMs,
  parseWorkspace,
  parseWorkspaceHeader,
  sameWorkspaceOwner,
} from "../dist/index.js";

test("createMxrClient validates baseUrl upfront", () => {
  for (const bad of ["", "   ", "ftp://127.0.0.1:42829", "http://user:pass@127.0.0.1:42829", "http://127.0.0.1:42829?a=1", "http://127.0.0.1:42829#frag"]) {
    assert.throws(
      () => createMxrClient({ baseUrl: bad }),
      (error) => isMxrError(error) && error.code === "invalid_base_url",
      `expected invalid_base_url for ${JSON.stringify(bad)}`,
    );
  }
  const client = createMxrClient({ baseUrl: "  http://127.0.0.1:42829///  " });
  assert.equal(client.baseUrl, "http://127.0.0.1:42829");
});

test("parseBridgeError handles standard, remote-message, 401, Retry-After and long text bodies", () => {
  const stdHeaders = new Headers({ "retry-after": "12", "x-mxr-request-id": "req-9" });
  const std = parseBridgeError(
    429,
    "Too Many Requests",
    JSON.stringify({
      error: "Rate limited",
      code: "rate_limited",
      details: { retry_seconds: 12 },
    }),
    { headers: stdHeaders },
  );
  assert.ok(isBridgeRequestError(std));
  assert.equal(std.status, 429);
  assert.equal(std.message, "Rate limited");
  assert.equal(std.code, "rate_limited");
  assert.equal(std.details.retry_seconds, 12);
  assert.equal(std.retryAfterMs, 12_000);
  assert.equal(std.requestId, "req-9");

  const remote = parseBridgeError(
    429,
    "Too Many Requests",
    JSON.stringify({ error: "rate_limited", message: "Too many sign-in attempts" }),
  );
  assert.equal(remote.code, "rate_limited");
  assert.equal(remote.message, "Too many sign-in attempts");

  const unauth = parseBridgeError(401, "Unauthorized", JSON.stringify({ error: "bad token", code: "unauthorized" }));
  assert.ok(isBridgeUnauthorizedError(unauth));
  assert.ok(unauth instanceof BridgeUnauthorizedError);

  const huge = "x".repeat(600);
  const plain = parseBridgeError(502, "Bad Gateway", huge);
  assert.ok(plain.message.length < 360);
  assert.ok(plain.message.endsWith("..."));

  const now = Date.UTC(2026, 11, 17, 15, 0, 0);
  assert.equal(parseRetryAfterMs("Thu, 17 Dec 2026 15:00:05 GMT", now), 5_000);
  assert.equal(parseRetryAfterMs("invalid", now), undefined);
});

test("parseWorkspace rejects empty strings and parseWorkspaceHeader flags malformed JSON", () => {
  assert.equal(parseWorkspace({ workspace_id: "", recovery_generation: "g1" }), undefined);
  assert.equal(parseWorkspace({ workspace_id: "w1", recovery_generation: "   " }), undefined);

  const a = parseWorkspace({ workspace_id: "ws-1", recovery_generation: "gen-1" });
  const b = parseWorkspace({ workspace_id: "ws-1", recovery_generation: "gen-1" });
  const c = parseWorkspace({ workspace_id: "ws-1", recovery_generation: "gen-2" });
  assert.equal(sameWorkspaceOwner(a, b), true);
  assert.equal(sameWorkspaceOwner(a, c), false);

  assert.deepEqual(parseWorkspaceHeader(null), { ok: true, workspace: undefined });
  assert.equal(parseWorkspaceHeader("{not json").ok, false);
  assert.equal(parseWorkspaceHeader('{"workspace_id":""}').ok, false);
});

test("normalizeDaemonEvent preserves known variants and wraps unknown future events", () => {
  const known = normalizeDaemonEvent({
    event: "SyncCompleted",
    account_id: "work",
    messages_synced: 4,
  });
  assert.deepEqual(known, {
    event: "SyncCompleted",
    type: "SyncCompleted",
    account_id: "work",
    messages_synced: 4,
  });

  const unknown = normalizeDaemonEvent({ event: "FutureEventV9", extra: 123 });
  assert.deepEqual(unknown, {
    type: "Unknown",
    event: "FutureEventV9",
    raw: { event: "FutureEventV9", extra: 123 },
  });
});

test("single-flight 401 refresh deduplicates 10 concurrent callers and clears lock on failure", async () => {
  let tokenVersion = 1;
  let refreshCalls = 0;
  let shouldFailRefresh = false;

  const client = createMxrClient({
    baseUrl: "http://127.0.0.1:42829",
    retry: { maxRetries: 0 },
    fetch: async (url, init = {}) => {
      if (url.endsWith("/api/v1/auth/local-token")) {
        refreshCalls += 1;
        await new Promise((r) => setTimeout(r, 15));
        if (shouldFailRefresh) return new Response("forbidden", { status: 403 });
        return new Response(JSON.stringify({ token: `tok-${tokenVersion}` }), {
          status: 200,
          headers: { "content-type": "application/json" },
        });
      }
      const auth = new Headers(init.headers).get("authorization");
      if (auth !== `Bearer tok-${tokenVersion}`) {
        return new Response(JSON.stringify({ error: "expired", code: "unauthorized" }), {
          status: 401,
          headers: { "content-type": "application/json" },
        });
      }
      return new Response(JSON.stringify({ ok: true }), {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    },
  });

  await client.get("/api/v1/admin/status");
  assert.equal(refreshCalls, 1);

  tokenVersion = 2;
  const results = await Promise.all(
    Array.from({ length: 10 }, () => client.get("/api/v1/admin/status")),
  );
  assert.equal(results.length, 10);
  assert.equal(refreshCalls, 2);

  tokenVersion = 3;
  shouldFailRefresh = true;
  await assert.rejects(() => client.get("/api/v1/admin/status"), isBridgeUnauthorizedError);
  assert.equal(refreshCalls, 3);

  shouldFailRefresh = false;
  await client.get("/api/v1/admin/status");
  assert.equal(refreshCalls, 4);
});

test("late 401 for an already superseded token does not refresh again", { timeout: 5_000 }, async () => {
  let tokenVersion = 1;
  let refreshCalls = 0;
  let releaseLate;
  const lateGate = new Promise((resolve) => {
    releaseLate = resolve;
  });
  let heldStale = false;
  let lateUnauthorizedAfterRefreshes = 0;
  let rotatedSuccesses = 0;

  const client = createMxrClient({
    baseUrl: "http://127.0.0.1:42829",
    retry: { maxRetries: 0 },
    fetch: async (url, init = {}) => {
      const href = String(url);
      if (href.endsWith("/api/v1/auth/local-token")) {
        refreshCalls += 1;
        return new Response(JSON.stringify({ token: `tok-${tokenVersion}` }), {
          status: 200,
          headers: { "content-type": "application/json" },
        });
      }
      const auth = new Headers(init.headers).get("authorization");
      if (auth !== `Bearer tok-${tokenVersion}`) {
        if (!heldStale) {
          heldStale = true;
          await lateGate;
          lateUnauthorizedAfterRefreshes = refreshCalls;
        }
        return new Response(JSON.stringify({ error: "expired", code: "unauthorized" }), {
          status: 401,
          headers: { "content-type": "application/json" },
        });
      }
      if (tokenVersion === 2) {
        rotatedSuccesses += 1;
        if (rotatedSuccesses === 7) releaseLate();
      }
      return new Response(JSON.stringify({ ok: true }), {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    },
  });

  await client.get("/api/v1/admin/status");
  assert.equal(refreshCalls, 1);

  tokenVersion = 2;
  const results = await Promise.all(
    Array.from({ length: 8 }, () => client.get("/api/v1/admin/status")),
  );
  assert.equal(results.length, 8);
  assert.equal(heldStale, true);
  assert.equal(lateUnauthorizedAfterRefreshes, 2);
  assert.equal(rotatedSuccesses, 8);
  assert.equal(refreshCalls, 2);
});

test("late 401 joins an in-flight refresh instead of reusing a rejected token", { timeout: 5_000 }, async () => {
  let tokenVersion = 1;
  let refreshCalls = 0;
  let releaseLate;
  const lateGate = new Promise((resolve) => {
    releaseLate = resolve;
  });
  let releaseRefresh;
  const refreshGate = new Promise((resolve) => {
    releaseRefresh = resolve;
  });
  let heldStale = false;
  let refreshHeld = false;
  let lateUnauthorized = false;
  let v2Successes = 0;
  let rejectedV2Retries = 0;

  const client = createMxrClient({
    baseUrl: "http://127.0.0.1:42829",
    retry: { maxRetries: 0 },
    fetch: async (url, init = {}) => {
      const href = String(url);
      if (href.endsWith("/api/v1/auth/local-token")) {
        refreshCalls += 1;
        if (tokenVersion === 3) {
          refreshHeld = true;
          await refreshGate;
        }
        return new Response(JSON.stringify({ token: `tok-${tokenVersion}` }), {
          status: 200,
          headers: { "content-type": "application/json" },
        });
      }
      const auth = new Headers(init.headers).get("authorization");
      if (refreshHeld && auth === "Bearer tok-2") rejectedV2Retries += 1;
      if (auth !== `Bearer tok-${tokenVersion}`) {
        if (auth === "Bearer tok-1" && !heldStale && tokenVersion === 2) {
          heldStale = true;
          await lateGate;
          lateUnauthorized = true;
        }
        return new Response(JSON.stringify({ error: "expired", code: "unauthorized" }), {
          status: 401,
          headers: { "content-type": "application/json" },
        });
      }
      if (tokenVersion === 2) v2Successes += 1;
      return new Response(JSON.stringify({ ok: true }), {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    },
  });

  await client.get("/api/v1/admin/status");
  assert.equal(refreshCalls, 1);

  tokenVersion = 2;
  const rotated = Promise.all(Array.from({ length: 8 }, () => client.get("/api/v1/admin/status")));
  await waitForGate(() => v2Successes === 7 && heldStale);
  assert.equal(refreshCalls, 2);

  tokenVersion = 3;
  const secondRotation = client.get("/api/v1/admin/status");
  await waitForGate(() => refreshHeld);
  releaseLate();
  await waitForGate(() => lateUnauthorized);
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(rejectedV2Retries, 0);
  releaseRefresh();

  const results = await rotated;
  await secondRotation;
  assert.equal(results.length, 8);
  assert.equal(refreshCalls, 3);
});

test("late 401 refreshes again when the installed token was also rejected", { timeout: 5_000 }, async () => {
  let tokenVersion = 1;
  let refreshCalls = 0;
  let releaseLate;
  const lateGate = new Promise((resolve) => {
    releaseLate = resolve;
  });
  let heldStale = false;
  let v2Successes = 0;

  const client = createMxrClient({
    baseUrl: "http://127.0.0.1:42829",
    retry: { maxRetries: 0 },
    fetch: async (url, init = {}) => {
      const href = String(url);
      if (href.endsWith("/api/v1/auth/local-token")) {
        refreshCalls += 1;
        return new Response(JSON.stringify({ token: `tok-${tokenVersion}` }), {
          status: 200,
          headers: { "content-type": "application/json" },
        });
      }
      const auth = new Headers(init.headers).get("authorization");
      if (auth !== `Bearer tok-${tokenVersion}`) {
        if (auth === "Bearer tok-1" && !heldStale && tokenVersion === 2) {
          heldStale = true;
          await lateGate;
        }
        return new Response(JSON.stringify({ error: "expired", code: "unauthorized" }), {
          status: 401,
          headers: { "content-type": "application/json" },
        });
      }
      if (tokenVersion === 2) v2Successes += 1;
      return new Response(JSON.stringify({ ok: true }), {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    },
  });

  await client.get("/api/v1/admin/status");
  tokenVersion = 2;
  const rotated = Promise.all(Array.from({ length: 8 }, () => client.get("/api/v1/admin/status")));
  await waitForGate(() => v2Successes === 7 && heldStale);
  tokenVersion = 3;
  releaseLate();
  const results = await rotated;
  assert.equal(results.length, 8);
  assert.equal(refreshCalls, 3);
});

test("failed refresh does not let a late 401 reuse the rejected token", { timeout: 5_000 }, async () => {
  let tokenVersion = 1;
  let refreshCalls = 0;
  let failRefresh = false;
  let releaseLate;
  const lateGate = new Promise((resolve) => {
    releaseLate = resolve;
  });
  let heldStale = false;
  let refreshFailed = false;
  let rejectedV2Retries = 0;

  const client = createMxrClient({
    baseUrl: "http://127.0.0.1:42829",
    retry: { maxRetries: 0 },
    fetch: async (url, init = {}) => {
      const href = String(url);
      if (href.endsWith("/api/v1/auth/local-token")) {
        refreshCalls += 1;
        if (failRefresh) {
          refreshFailed = true;
          return new Response("forbidden", { status: 403 });
        }
        return new Response(JSON.stringify({ token: `tok-${tokenVersion}` }), {
          status: 200,
          headers: { "content-type": "application/json" },
        });
      }
      const auth = new Headers(init.headers).get("authorization");
      if (refreshFailed && refreshCalls === 2 && auth === "Bearer tok-2") rejectedV2Retries += 1;
      if (auth !== `Bearer tok-${tokenVersion}`) {
        if (auth === "Bearer tok-1" && !heldStale && tokenVersion === 2) {
          heldStale = true;
          await lateGate;
        }
        return new Response(JSON.stringify({ error: "expired", code: "unauthorized" }), {
          status: 401,
          headers: { "content-type": "application/json" },
        });
      }
      return new Response(JSON.stringify({ ok: true }), {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    },
  });

  await client.get("/api/v1/admin/status");
  tokenVersion = 2;
  const late = client.get("/api/v1/admin/status");
  await waitForGate(() => heldStale);
  failRefresh = true;
  await assert.rejects(() => client.get("/api/v1/admin/status"), isBridgeUnauthorizedError);
  assert.equal(refreshFailed, true);
  failRefresh = false;
  releaseLate();
  await late;
  assert.equal(rejectedV2Retries, 0);
  assert.equal(refreshCalls, 3);
});

test("older token resolution does not overwrite a newer installed token", { timeout: 5_000 }, async () => {
  let tokenVersion = 1;
  let releaseStale;
  const staleGate = new Promise((resolve) => {
    releaseStale = resolve;
  });
  let releaseStaleResponse;
  const staleResponseGate = new Promise((resolve) => {
    releaseStaleResponse = resolve;
  });
  let releaseFirst;
  const firstGate = new Promise((resolve) => {
    releaseFirst = resolve;
  });
  let releaseCurrent;
  const currentGate = new Promise((resolve) => {
    releaseCurrent = resolve;
  });
  let delayNextNonForce = false;
  let staleStarted = false;
  let holdFirst = false;
  let firstHeld = false;
  let holdCurrent = false;
  let currentHeld = false;
  let staleSent = false;
  let holdStaleResponse = false;
  let retriedWithV1 = false;

  const client = createMxrClient({
    baseUrl: "http://127.0.0.1:42829",
    autoLocalToken: false,
    retry: { maxRetries: 0 },
    token: async ({ forceRefresh }) => {
      if (!forceRefresh && delayNextNonForce) {
        delayNextNonForce = false;
        staleStarted = true;
        await staleGate;
        return "tok-1";
      }
      return `tok-${tokenVersion}`;
    },
    fetch: async (url, init = {}) => {
      const auth = new Headers(init.headers).get("authorization");
      if (auth === "Bearer tok-1" && holdFirst && !firstHeld) {
        firstHeld = true;
        await firstGate;
      }
      if (auth === "Bearer tok-1" && holdStaleResponse) {
        staleSent = true;
        await staleResponseGate;
      }
      if (auth === "Bearer tok-2" && holdCurrent && !currentHeld) {
        currentHeld = true;
        await currentGate;
      }
      if (auth === "Bearer tok-1" && tokenVersion === 3) retriedWithV1 = true;
      if (auth !== `Bearer tok-${tokenVersion}`) {
        return new Response(JSON.stringify({ error: "expired", code: "unauthorized" }), {
          status: 401,
          headers: { "content-type": "application/json" },
        });
      }
      return new Response(JSON.stringify({ ok: true }), {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    },
  });

  await client.get("/api/v1/admin/status");

  holdFirst = true;
  const first = client.get("/api/v1/admin/status");
  await waitForGate(() => firstHeld);

  delayNextNonForce = true;
  const stale = client.get("/api/v1/admin/status");
  await waitForGate(() => staleStarted);

  tokenVersion = 2;
  holdFirst = false;
  releaseFirst();
  await first;

  holdStaleResponse = true;
  releaseStale();
  await waitForGate(() => staleSent);

  holdCurrent = true;
  const current = client.get("/api/v1/admin/status");
  await waitForGate(() => currentHeld);

  tokenVersion = 3;
  releaseCurrent();
  await current;
  assert.equal(retriedWithV1, false);
  releaseStaleResponse();
  await stale;
});

async function waitForGate(predicate) {
  const started = Date.now();
  while (!predicate()) {
    if (Date.now() - started > 2_000) throw new Error("timed out waiting for test gate");
    await new Promise((resolve) => setImmediate(resolve));
  }
}

test("safe retry policy retries GET on 503/429/network and never auto-retries POST", async () => {
  let getAttempts = 0;
  let postAttempts = 0;
  const hookEvents = [];

  const client = createMxrClient({
    baseUrl: "http://127.0.0.1:42829",
    token: "fixed",
    autoLocalToken: false,
    retry: { maxRetries: 2, initialDelayMs: 5, maxDelayMs: 50, jitterRatio: 0 },
    hooks: {
      onRequest: ({ method, attempt }) => hookEvents.push(`req:${method}:${attempt}`),
      onResponse: ({ method, attempt, response }) =>
        hookEvents.push(`res:${method}:${attempt}:${response.status}`),
      onError: ({ method, attempt, willRetry }) =>
        hookEvents.push(`err:${method}:${attempt}:${willRetry}`),
    },
    fetch: async (url, init = {}) => {
      if (init.method === "GET" && url.endsWith("/api/v1/admin/status")) {
        getAttempts += 1;
        if (getAttempts === 1) throw new TypeError("socket hang up");
        if (getAttempts === 2) {
          return new Response(JSON.stringify({ error: "busy" }), {
            status: 429,
            headers: { "content-type": "application/json", "retry-after": "0" },
          });
        }
        return new Response(JSON.stringify({ healthy: true }), {
          status: 200,
          headers: { "content-type": "application/json" },
        });
      }
      if (init.method === "POST") {
        postAttempts += 1;
        return new Response(JSON.stringify({ error: "boom" }), {
          status: 503,
          headers: { "content-type": "application/json" },
        });
      }
      return new Response("not found", { status: 404 });
    },
  });

  const status = await client.get("/api/v1/admin/status");
  assert.equal(getAttempts, 3);
  assert.deepEqual(status, { healthy: true });
  assert.ok(hookEvents.includes("err:GET:0:true"));
  assert.ok(hookEvents.includes("err:GET:1:true"));

  await assert.rejects(
    () => client.post("/api/v1/mail/sync/all"),
    (err) => isBridgeRequestError(err) && err.status === 503,
  );
  assert.equal(postAttempts, 1);

  await assert.rejects(
    () => client.post("/api/v1/mail/sync/all", { retry: { maxRetries: 1, initialDelayMs: 1 } }),
    (err) => isBridgeRequestError(err) && err.status === 503,
  );
  assert.equal(postAttempts, 3);
});

test("distinguishes BridgeTimeoutError from user AbortError and respects pre-aborted signal", async () => {
  let fetchCalled = 0;
  const client = createMxrClient({
    baseUrl: "http://127.0.0.1:42829",
    token: "fixed",
    autoLocalToken: false,
    retry: { maxRetries: 0 },
    fetch: async (_url, init = {}) => {
      fetchCalled += 1;
      return await new Promise((_resolve, reject) => {
        init.signal?.addEventListener("abort", () => reject(init.signal.reason), { once: true });
      });
    },
  });

  const preAborted = new AbortController();
  preAborted.abort(new DOMException("Cancelled", "AbortError"));
  await assert.rejects(
    () => client.get("/api/v1/health", { signal: preAborted.signal }),
    (err) => err?.name === "AbortError",
  );
  assert.equal(fetchCalled, 0);

  await assert.rejects(
    () => client.get("/api/v1/health", { timeoutMs: 20 }),
    (err) => isBridgeTimeoutError(err) && err.timeoutMs === 20,
  );
  assert.equal(fetchCalled, 1);

  await assert.rejects(
    () => client.get("/api/v1/health", { expiresAt: Date.now() - 1 }),
    isBridgeTimeoutError,
  );
  assert.equal(fetchCalled, 1);
});

test("preserves binary bytes, supports 304 via requestRaw, rejects non-JSON replies, and enforces workspace", async () => {
  const pngBytes = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0xff, 0x00]);
  const client = createMxrClient({
    baseUrl: "http://127.0.0.1:42829",
    token: "fixed",
    autoLocalToken: false,
    retry: { maxRetries: 0 },
    workspace: { workspace_id: "ws-expected", recovery_generation: "gen-1" },
    enforceWorkspace: true,
    fetch: async (url, init = {}) => {
      const headers = new Headers(init.headers);
      if (url.includes("/inline-image")) {
        if (headers.get("if-none-match") === '"etag-1"') {
          return new Response(null, { status: 304 });
        }
        return new Response(pngBytes, {
          status: 200,
          headers: { "content-type": "image/png" },
        });
      }
      if (url.includes("/plain")) {
        return new Response("12345", {
          status: 200,
          headers: { "content-type": "text/plain" },
        });
      }
      if (url.includes("/wrong-workspace")) {
        return new Response(JSON.stringify({ ok: true }), {
          status: 200,
          headers: {
            "content-type": "application/json",
            "x-mxr-workspace": JSON.stringify({
              workspace_id: "ws-other",
              recovery_generation: "gen-9",
            }),
          },
        });
      }
      if (url.includes("/tailnet")) {
        return new Response(JSON.stringify({ error: "tailnet required" }), {
          status: 403,
          headers: {
            "content-type": "application/json",
            "x-mxr-tailnet-required": "1",
          },
        });
      }
      return new Response(null, { status: 204 });
    },
  });

  const gotBytes = await client.get("/api/v1/mail/messages/{message_id}/inline-image", {
    params: { path: { message_id: "m1" }, query: { source: "cid:1" } },
    parseAs: "bytes",
  });
  assert.deepEqual(gotBytes, pngBytes);

  const notModified = await client.requestRaw(
    "get",
    "/api/v1/mail/messages/{message_id}/inline-image",
    {
      params: { path: { message_id: "m1" }, query: { source: "cid:1" } },
      headers: { "If-None-Match": '"etag-1"' },
    },
  );
  assert.equal(notModified.status, 304);

  await assert.rejects(client.request("get", "/api/v1/plain"), {
    code: "unexpected_content_type",
    message: /text\/plain/,
  });
  assert.strictEqual(await client.request("get", "/api/v1/plain", { parseAs: "text" }), "12345");

  await assert.rejects(
    () => client.request("get", "/api/v1/wrong-workspace"),
    (err) =>
      isWorkspaceConflictError(err) &&
      err instanceof WorkspaceConflictError &&
      err.expected?.workspace_id === "ws-expected" &&
      err.actual?.workspace_id === "ws-other",
  );

  await assert.rejects(
    () => client.request("get", "/api/v1/tailnet"),
    (err) => isBridgeNetworkError(err) && err instanceof BridgeNetworkError,
  );
});

test("interpolatePath rejects missing path params and strips null/undefined query values", async () => {
  const seenUrls = [];
  const client = createMxrClient({
    baseUrl: "http://127.0.0.1:42829",
    token: "fixed",
    autoLocalToken: false,
    retry: { maxRetries: 0 },
    fetch: async (url) => {
      seenUrls.push(url);
      return new Response(JSON.stringify({ ok: true }), {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    },
  });

  await assert.rejects(
    () => client.request("get", "/api/v1/mail/threads/{id}"),
    (err) => isMxrError(err) && err.code === "missing_path_param",
  );

  await client.request("get", "/api/v1/admin/activity", {
    params: {
      query: {
        source: ["web", undefined, null, "cli"],
        empty: undefined,
      },
    },
  });
  assert.equal(seenUrls[0], "http://127.0.0.1:42829/api/v1/admin/activity?source=web&source=cli");
});

test("SseParser handles BOM, chunk-split CRLF, retry field, and WHATWG empty-data rule", () => {
  const parser = new SseParser();
  const part1 = parser.feed("\uFEFFid: 1\r\nevent: daemon\r\nretry: 1500\r\ndata: {\"a\":1}\r");
  assert.equal(part1.length, 0);
  const part2 = parser.feed("\ndata: {\"b\":2}\r\n\r\n");
  assert.equal(part2.length, 1);
  assert.equal(part2[0].id, "1");
  assert.equal(part2[0].event, "daemon");
  assert.equal(part2[0].retryMs, 1500);
  assert.equal(part2[0].data, "{\"a\":1}\n{\"b\":2}");

  const noData = parser.feed("id: 2\nevent: noop\n\n");
  assert.equal(noData.length, 0);
});

test("fetchLocalToken propagates caller abort and returns undefined on non-200 or network error", async () => {
  const ac = new AbortController();
  ac.abort(new DOMException("Aborted", "AbortError"));
  await assert.rejects(
    () => fetchLocalToken("http://127.0.0.1:42829", { signal: ac.signal }),
    (err) => err?.name === "AbortError",
  );

  assert.equal(
    await fetchLocalToken("http://127.0.0.1:42829", {
      fetch: async () => new Response("nope", { status: 404 }),
    }),
    undefined,
  );
  assert.equal(
    await fetchLocalToken("http://127.0.0.1:42829", {
      fetch: async () => {
        throw new Error("ECONNREFUSED");
      },
    }),
    undefined,
  );
});

test("expectReply narrows matching kind and throws unexpected_reply on mismatch", () => {
  const ack = expectReply({ kind: "Ack" }, "Ack");
  assert.equal(ack.kind, "Ack");

  assert.throws(
    () => expectReply({ kind: "Ack" }, "Body"),
    (err) => isMxrError(err) && err.code === "unexpected_reply" && /Expected.*"Body".*"Ack"/.test(err.message),
  );
});

test("queryKey returns exact 2-tuple prefix when params omitted and 3-tuple when provided", () => {
  const client = createMxrClient({ baseUrl: "http://127.0.0.1:42829" });
  assert.deepEqual(client.queryKey("/api/v1/mail/search"), ["mxr", "/api/v1/mail/search"]);
  assert.deepEqual(client.queryKey("/api/v1/mail/search", { query: { q: "invoice" } }), [
    "mxr",
    "/api/v1/mail/search",
    { query: { q: "invoice" } },
  ]);
});

test("a bound client sends its workspace on mutations and on the reads that need it", async () => {
  const workspace = { workspace_id: "ws", recovery_generation: "gen" };
  const sent = [];
  const client = createMxrClient({
    baseUrl: "http://127.0.0.1:42829",
    token: "t",
    workspace,
    fetch: async (url, init) => {
      sent.push([new URL(url).pathname, init.headers.get("x-mxr-workspace")]);
      return Response.json({});
    },
  });
  await client.get("/api/v1/admin/status");
  await client.get("/api/v1/mail/drafts");
  await client.get("/api/v1/mail/drafts/{draft_id}/sync-status", {
    params: { path: { draft_id: "d1" } },
  });
  await client.del("/api/v1/mail/scheduled-sends/{draft_id}", {
    params: { path: { draft_id: "d1" } },
  });
  const header = JSON.stringify(workspace);
  assert.equal(client.workspaceBound, true);
  assert.deepEqual(sent, [
    ["/api/v1/admin/status", null],
    ["/api/v1/mail/drafts", header],
    ["/api/v1/mail/drafts/d1/sync-status", header],
    ["/api/v1/mail/scheduled-sends/d1", header],
  ]);
});
