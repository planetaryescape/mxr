import assert from "node:assert/strict";
import { createServer } from "node:http";
import { test } from "node:test";

import {
  BridgeTimeoutError,
  BridgeUnauthorizedError,
  createMxrClient,
  isBridgeRequestError,
  isBridgeTimeoutError,
} from "../dist/index.js";

function startServer(handler) {
  return new Promise((resolve) => {
    const server = createServer(handler);
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      resolve({
        baseUrl: `http://127.0.0.1:${address.port}`,
        close: () =>
          new Promise((done) => {
            server.closeAllConnections?.();
            server.close(() => done());
          }),
      });
    });
  });
}

test("live HTTP server: concurrent 401 rotation, Retry-After 429, binary PNG, 304 and timeout", async () => {
  let activeToken = "tok-v1";
  let tokenEndpointHits = 0;
  let flakyHits = 0;
  const pngPayload = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0xfe, 0x00, 0x42]);

  const srv = await startServer((req, res) => {
    const url = new URL(req.url, "http://127.0.0.1");
    if (url.pathname === "/api/v1/health") {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ ok: true }));
      return;
    }

    if (url.pathname === "/api/v1/auth/local-token") {
      tokenEndpointHits += 1;
      setTimeout(() => {
        res.writeHead(200, { "content-type": "application/json" });
        res.end(JSON.stringify({ token: activeToken }));
      }, 20);
      return;
    }

    if (req.headers.authorization !== `Bearer ${activeToken}`) {
      res.writeHead(401, { "content-type": "application/json" });
      res.end(JSON.stringify({ error: "expired", code: "unauthorized" }));
      return;
    }

    if (url.pathname === "/api/v1/admin/status") {
      res.writeHead(200, {
        "content-type": "application/json",
        "x-mxr-workspace": JSON.stringify({
          workspace_id: "ws-live",
          recovery_generation: "gen-1",
        }),
      });
      res.end(JSON.stringify({ ok: true }));
      return;
    }

    if (url.pathname === "/api/v1/flaky") {
      flakyHits += 1;
      if (flakyHits === 1) {
        res.writeHead(429, { "content-type": "application/json", "retry-after": "0" });
        res.end(JSON.stringify({ error: "slow down", code: "rate_limited" }));
        return;
      }
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ attempt: flakyHits }));
      return;
    }

    if (url.pathname === "/api/v1/mail/messages/m1/inline-image") {
      if (req.headers["if-none-match"] === '"sha-1"') {
        res.writeHead(304);
        res.end();
        return;
      }
      res.writeHead(200, { "content-type": "image/png", etag: '"sha-1"' });
      res.end(pngPayload);
      return;
    }

    if (url.pathname === "/api/v1/hang") {
      return;
    }

    res.writeHead(404, { "content-type": "application/json" });
    res.end(JSON.stringify({ error: "not found", code: "not_found" }));
  });

  try {
    const observedWorkspaces = [];
    const client = createMxrClient({
      baseUrl: srv.baseUrl,
      onWorkspace: (ws) => observedWorkspaces.push(ws),
      retry: { maxRetries: 2, initialDelayMs: 5, maxDelayMs: 50, jitterRatio: 0 },
    });

    await client.get("/api/v1/admin/status");
    assert.equal(tokenEndpointHits, 1);
    assert.deepEqual(observedWorkspaces[0], {
      workspace_id: "ws-live",
      recovery_generation: "gen-1",
    });

    activeToken = "tok-v2";
    await Promise.all(Array.from({ length: 8 }, () => client.get("/api/v1/admin/status")));
    assert.equal(tokenEndpointHits, 2);

    const flaky = await client.request("get", "/api/v1/flaky");
    assert.deepEqual(flaky, { attempt: 2 });

    const bytes = await client.get("/api/v1/mail/messages/{message_id}/inline-image", {
      params: { path: { message_id: "m1" }, query: { source: "cid:logo" } },
      parseAs: "bytes",
    });
    assert.deepEqual(Buffer.from(bytes), pngPayload);

    const cached = await client.requestRaw(
      "get",
      "/api/v1/mail/messages/{message_id}/inline-image",
      {
        params: { path: { message_id: "m1" }, query: { source: "cid:logo" } },
        headers: { "If-None-Match": '"sha-1"' },
      },
    );
    assert.equal(cached.status, 304);

    await assert.rejects(
      () => client.request("get", "/api/v1/hang", { timeoutMs: 40, retry: false }),
      (err) => isBridgeTimeoutError(err) && err instanceof BridgeTimeoutError,
    );
  } finally {
    await srv.close();
  }
});

test("live SSE server: split CRLF, split UTF-8, reset cursor, 401 refresh, callback isolation and AsyncIterable break cleanup", async () => {
  let activeToken = "sse-tok-1";
  let streamConnections = 0;
  let serverSawClose = false;
  const seenLastEventIds = [];

  const srv = await startServer((req, res) => {
    const url = new URL(req.url, "http://127.0.0.1");
    if (url.pathname === "/api/v1/health") {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ ok: true }));
      return;
    }

    if (url.pathname === "/api/v1/auth/local-token") {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ token: activeToken }));
      return;
    }

    if (url.pathname === "/api/v1/events/stream") {
      streamConnections += 1;
      if (req.headers.authorization !== `Bearer ${activeToken}`) {
        res.writeHead(401, { "content-type": "application/json" });
        res.end(JSON.stringify({ error: "expired", code: "unauthorized" }));
        return;
      }

      seenLastEventIds.push(req.headers["last-event-id"] ?? null);
      req.on("close", () => {
        serverSawClose = true;
      });

      res.writeHead(200, {
        "content-type": "text/event-stream",
        "cache-control": "no-cache",
        "x-mxr-workspace": JSON.stringify({
          workspace_id: "ws-sse",
          recovery_generation: "gen-2",
        }),
      });

      if (streamConnections === 2) {
        res.write(": ping\r\n");
        const emojiBytes = Buffer.from(
          'id: boot1:1\r\nevent: daemon\r\ndata: {"event":"OperationProgress","operation_id":"op1","operation":"sync","current":1,"message":"Hi \u{1F680}"}\r',
          "utf8",
        );
        const splitAt = emojiBytes.length - 3;
        res.write(emojiBytes.subarray(0, splitAt));
        setTimeout(() => {
          res.write(emojiBytes.subarray(splitAt));
          res.write("\n\r\n");
          res.write(
            'event: reset\r\nid: boot1:5\r\ndata: {"cursor":"boot1:5","reason":"cannot_calculate_changes"}\r\n\r\n',
          );
          res.write(
            'id: boot1:6\r\nevent: daemon\r\ndata: {"event":"SyncCompleted","account_id":"work","messages_synced":3}\r\n\r\n',
          );
        }, 15);
      } else {
        res.write(
          'id: boot1:10\r\nevent: daemon\r\ndata: {"event":"SyncCompleted","account_id":"personal","messages_synced":1}\r\n\r\n',
        );
      }
      return;
    }

    res.writeHead(404);
    res.end();
  });

  try {
    const workspaces = [];
    const client = createMxrClient({
      baseUrl: srv.baseUrl,
      onWorkspace: (ws) => workspaces.push(ws),
    });

    await client.get("/api/v1/health");
    activeToken = "sse-tok-2";
    const events = [];
    const errors = [];
    let heartbeats = 0;
    const resets = [];

    const sub = client.subscribeEvents({
      onHeartbeat: () => {
        heartbeats += 1;
      },
      onReset: (r) => resets.push(r),
      onError: (err) => errors.push(err),
      onEvent(ev) {
        events.push(ev);
        if (ev.type === "OperationProgress") {
          throw new Error("user callback bug must not break stream");
        }
        if (ev.type === "SyncCompleted") {
          sub.close();
        }
      },
    });

    await sub.done;

    assert.equal(heartbeats, 1);
    assert.equal(events.length, 3);
    assert.equal(events[0].type, "OperationProgress");
    assert.equal(events[0].message, "Hi \u{1F680}");
    assert.equal(events[1].type, "EventsLagged");
    assert.equal(events[2].type, "SyncCompleted");
    assert.equal(events[2].messages_synced, 3);
    assert.deepEqual(resets, [{ cursor: "boot1:5", reason: "cannot_calculate_changes" }]);
    assert.equal(errors.length, 1);
    assert.match(errors[0].message, /user callback bug/);
    assert.deepEqual(workspaces[0], { workspace_id: "ws-sse", recovery_generation: "gen-2" });

    serverSawClose = false;
    const asyncReceived = [];
    for await (const ev of client.events({ lastEventId: "boot1:9" })) {
      asyncReceived.push(ev);
      break;
    }
    assert.equal(asyncReceived.length, 1);
    assert.equal(asyncReceived[0].type, "SyncCompleted");
    assert.equal(seenLastEventIds.at(-1), "boot1:9");
    await new Promise((r) => setTimeout(r, 25));
    assert.equal(serverSawClose, true);
  } finally {
    await srv.close();
  }
});

test("live SSE server: 403 terminates cleanly and idle watchdog reconnects silent streams", async () => {
  let mode = "forbidden";
  let silentConnections = 0;

  const srv = await startServer((req, res) => {
    if (req.url === "/api/v1/events/stream") {
      if (mode === "forbidden") {
        res.writeHead(403, { "content-type": "application/json" });
        res.end(JSON.stringify({ error: "cross-site refused", code: "cross_site" }));
        return;
      }
      silentConnections += 1;
      res.writeHead(200, { "content-type": "text/event-stream" });
      res.flushHeaders();
      if (silentConnections === 1) {
        return;
      }
      res.write('id: 2\nevent: daemon\ndata: {"event":"ContactsRefreshed"}\n\n');
      return;
    }
    res.writeHead(404);
    res.end();
  });

  try {
    const client = createMxrClient({
      baseUrl: srv.baseUrl,
      token: "fixed",
      autoLocalToken: false,
    });

    const forbiddenErrors = [];
    const sub403 = client.subscribeEvents({
      onEvent: () => {},
      onError: (err) => forbiddenErrors.push(err),
    });
    await sub403.done;
    assert.equal(forbiddenErrors.length, 1);
    assert.ok(isBridgeRequestError(forbiddenErrors[0]) && forbiddenErrors[0].status === 403);

    mode = "idle";
    const idleErrors = [];
    const received = [];
    const subIdle = client.subscribeEvents({
      idleTimeoutMs: 200,
      minBackoffMs: 10,
      jitterRatio: 0,
      onError: (err) => idleErrors.push(err),
      onEvent(ev) {
        received.push(ev);
        subIdle.close();
      },
    });
    await subIdle.done;
    assert.equal(silentConnections, 2);
    assert.equal(received[0].type, "ContactsRefreshed");
    assert.ok(idleErrors.some((err) => isBridgeTimeoutError(err)));
  } finally {
    await srv.close();
  }
});

test("live SSE server: unrecoverable 401 surfaces BridgeUnauthorizedError and stops", async () => {
  let hits = 0;
  const srv = await startServer((req, res) => {
    if (req.url === "/api/v1/events/stream") {
      hits += 1;
      res.writeHead(401, { "content-type": "application/json" });
      res.end(JSON.stringify({ error: "revoked", code: "unauthorized" }));
      return;
    }
    res.writeHead(404);
    res.end();
  });

  try {
    const client = createMxrClient({
      baseUrl: srv.baseUrl,
      token: "revoked-bearer",
      autoLocalToken: false,
    });
    const errors = [];
    const sub = client.subscribeEvents({
      onEvent: () => {},
      onError: (err) => errors.push(err),
    });
    await sub.done;
    assert.equal(hits, 1);
    assert.equal(errors.length, 1);
    assert.ok(errors[0] instanceof BridgeUnauthorizedError);
  } finally {
    await srv.close();
  }
});

test("timeoutMs and the caller's signal still apply while the response body is stalled", async () => {
  const srv = await startServer((req, res) => {
    const status = req.url.endsWith("/health") ? 200 : 500;
    res.writeHead(status, { "content-type": "application/json" });
    res.write("{");
  });
  try {
    const client = createMxrClient({ baseUrl: srv.baseUrl, token: "t", retry: { maxRetries: 0 } });
    await assert.rejects(client.get("/api/v1/health", { timeoutMs: 100 }), isBridgeTimeoutError);
    await assert.rejects(client.get("/api/v1/admin/status", { timeoutMs: 100 }), isBridgeTimeoutError);

    const controller = new AbortController();
    setTimeout(() => controller.abort(), 100);
    await assert.rejects(client.get("/api/v1/health", { signal: controller.signal }), {
      name: "AbortError",
    });

    const raw = await client.requestRaw("get", "/api/v1/health", { timeoutMs: 100 });
    const rawController = new AbortController();
    const cancellable = await client.requestRaw("get", "/api/v1/health", {
      signal: rawController.signal,
    });
    setTimeout(() => rawController.abort(), 200);
    await assert.rejects(cancellable.text(), { name: "AbortError" });
    assert.equal(raw.bodyUsed, false);
    await raw.body.cancel();
  } finally {
    await srv.close();
  }
});

test("a connection dropped mid-body is a network error", async () => {
  const srv = await startServer((_req, res) => {
    res.writeHead(200, { "content-type": "application/json" });
    res.write("{");
    setTimeout(() => res.destroy(), 20);
  });
  try {
    const client = createMxrClient({ baseUrl: srv.baseUrl, token: "t", retry: { maxRetries: 0 } });
    await assert.rejects(client.get("/api/v1/health"), { name: "BridgeNetworkError" });
  } finally {
    await srv.close();
  }
});

test("an event stream sends the bound workspace and ends when the daemon changes mailbox", async () => {
  const workspace = { workspace_id: "ws", recovery_generation: "gen" };
  const headers = [];
  const srv = await startServer((req, res) => {
    headers.push(req.headers["x-mxr-workspace"]);
    res.writeHead(409, { "content-type": "application/json" });
    res.end(JSON.stringify({ error: "Workspace changed", code: "workspace_conflict" }));
  });
  try {
    const client = createMxrClient({
      baseUrl: srv.baseUrl,
      token: "fixed",
      workspace,
      workspaceMode: "all",
    });
    await assert.rejects(client.events()[Symbol.asyncIterator]().next(), {
      status: 409,
      code: "workspace_conflict",
    });
    assert.deepEqual(headers, [JSON.stringify(workspace)]);
  } finally {
    await srv.close();
  }
});
