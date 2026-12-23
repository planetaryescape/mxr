import assert from "node:assert/strict";
import { test } from "node:test";

import {
  BridgeNetworkError,
  BridgeRequestError,
  BridgeTimeoutError,
  MIN_PROTOCOL_VERSION,
  PROTOCOL_VERSION,
  WorkspaceConflictError,
  createMxrClient,
  createWorkspaceTracker,
  isBridgeUnavailableError,
} from "../dist/index.js";

const A = { workspace_id: "a", recovery_generation: "1" };
const B = { workspace_id: "b", recovery_generation: "1" };
const BASE = "http://127.0.0.1:42829";
const WORKSPACE_PATH = "/api/v1/mail/archive-operations/workspace";

function json(body, owner, status = 200) {
  return Response.json(body, {
    status,
    headers: owner ? { "x-mxr-workspace": JSON.stringify(owner) } : {},
  });
}

function client(fetch, options = {}) {
  return createMxrClient({
    baseUrl: BASE,
    token: "t",
    fetch,
    timeoutMs: 0,
    retry: { maxRetries: 0 },
    ...options,
  });
}

function pathOf(input) {
  return new URL(String(input)).pathname;
}

function eventStream(owner = A) {
  const encoder = new TextEncoder();
  let controller;
  const body = new ReadableStream({ start: (value) => (controller = value) });
  return {
    response: new Response(body, {
      headers: { "content-type": "text/event-stream", "x-mxr-workspace": JSON.stringify(owner) },
    }),
    send: (id, event) =>
      controller.enqueue(encoder.encode(`id: ${id}\nevent: daemon\ndata: ${JSON.stringify(event)}\n\n`)),
    end: () => controller.close(),
  };
}

async function until(check, what) {
  const deadline = Date.now() + 5_000;
  while (!check()) {
    if (Date.now() > deadline) assert.fail(`timed out waiting for ${what}`);
    await new Promise((resolve) => setTimeout(resolve, 2));
  }
}

test("a tracker learns the mailbox from replies and rejects a reply that arrives after a switch", async () => {
  const tracker = createWorkspaceTracker();
  let changes = 0;
  tracker.subscribe(() => (changes += 1));
  let answer = async () => json({ accounts: [] }, A);
  const mxr = client((...args) => answer(...args), { workspace: tracker });

  await mxr.get("/api/v1/platform/accounts");
  assert.deepEqual(tracker.current(), A);
  assert.equal(changes, 0, "learning the first mailbox is not a change");

  let release;
  answer = () => new Promise((resolve) => (release = resolve));
  const late = mxr.get("/api/v1/platform/accounts");
  await until(() => release, "the request");
  tracker.observe(B);
  release(json({ accounts: [{ secret: "a" }] }, A));
  await assert.rejects(late, WorkspaceConflictError);
  assert.deepEqual(tracker.current(), B, "a late reply does not move the tracker back");
  assert.equal(changes, 1);
});

test("the first owner call asks which mailbox is open, once, and sends it", async () => {
  const calls = [];
  const mxr = client(
    async (input, init) => {
      calls.push([pathOf(input), init.headers.get("x-mxr-workspace")]);
      return pathOf(input) === WORKSPACE_PATH ? json({ workspace: A }) : json({ drafts: [] });
    },
    { workspace: createWorkspaceTracker() },
  );
  await Promise.all([mxr.get("/api/v1/mail/drafts"), mxr.get("/api/v1/mail/drafts")]);
  assert.deepEqual(calls, [
    [WORKSPACE_PATH, null],
    ["/api/v1/mail/drafts", JSON.stringify(A)],
    ["/api/v1/mail/drafts", JSON.stringify(A)],
  ]);
});

test("a call for another mailbox is refused before it is sent", async () => {
  let sent = 0;
  const mxr = client(
    async () => {
      sent += 1;
      return json({});
    },
    { workspace: createWorkspaceTracker(B) },
  );
  await assert.rejects(
    mxr.post("/api/v1/mail/compose/session", { workspace: A, body: { kind: "new" } }),
    WorkspaceConflictError,
  );
  assert.equal(sent, 0);
});

test("every request and stream names the protocol version", async () => {
  assert.ok(MIN_PROTOCOL_VERSION <= PROTOCOL_VERSION);
  const seen = [];
  const stream = eventStream();
  const mxr = client(async (input, init) => {
    seen.push(init.headers.get("x-mxr-protocol"));
    return pathOf(input).endsWith("/stream") ? stream.response : json({});
  });
  await mxr.get("/api/v1/admin/status");
  const events = mxr.subscribeEvents({ onEvent() {} });
  await until(() => seen.length === 2, "the stream");
  events.close();
  await events.done;
  assert.deepEqual(seen, [String(PROTOCOL_VERSION), String(PROTOCOL_VERSION)]);
});

test("sendBefore stops a late send but lets a sent request finish", async () => {
  let sent = 0;
  const mxr = client(async () => {
    sent += 1;
    await new Promise((resolve) => setTimeout(resolve, 60));
    return json({ ok: true });
  });
  const body = { mutation_id: "m" };
  await assert.rejects(
    mxr.post("/api/v1/mail/mutations/undo", { body, sendBefore: Date.now() }),
    BridgeTimeoutError,
  );
  assert.equal(sent, 0);
  await mxr.post("/api/v1/mail/mutations/undo", { body, sendBefore: Date.now() + 30 });
  assert.equal(sent, 1);
});

test("mapError translates failures but never a caller's own abort", async () => {
  class AppError extends Error {}
  const mxr = client(
    async (_input, init) => {
      init.signal.throwIfAborted();
      throw new TypeError("refused");
    },
    { mapError: (error) => new AppError("app", { cause: error }) },
  );
  await assert.rejects(
    mxr.get("/api/v1/admin/status"),
    (error) => error instanceof AppError && error.cause instanceof BridgeNetworkError,
  );
  await assert.rejects(
    mxr.get("/api/v1/admin/status", { signal: AbortSignal.abort() }),
    (error) => error.name === "AbortError",
  );
});

test("isBridgeUnavailableError separates a missing daemon from a refused request", () => {
  const failure = (status, code, payload, headers) =>
    new BridgeRequestError(status, "x", code, undefined, { payload, headers: new Headers(headers) });
  assert.equal(isBridgeUnavailableError(new BridgeNetworkError()), true);
  assert.equal(isBridgeUnavailableError(failure(502, "connect", { code: "connect" })), true);
  assert.equal(isBridgeUnavailableError(failure(504)), true);
  assert.equal(isBridgeUnavailableError(failure(500, "internal", { code: "internal" })), false);
  assert.equal(isBridgeUnavailableError(failure(404)), false);
  assert.equal(isBridgeUnavailableError(failure(503, undefined, undefined, { "x-mxr-offline": "1" })), false);
});

test("a stream reports its state and cursor, resumes on reconnect and stays down while paused", async () => {
  const streams = [];
  const cursors = [];
  const states = [];
  const asked = [];
  const received = [];
  let down = false;
  const mxr = client(async (_input, init) => {
    asked.push(init.headers.get("last-event-id"));
    if (down) throw new TypeError("refused");
    const stream = eventStream();
    streams.push(stream);
    return stream.response;
  });
  const events = mxr.subscribeEvents({
    minBackoffMs: 1,
    maxBackoffMs: 2,
    onEvent: (event) => received.push(event),
    onCursor: (cursor) => cursors.push(cursor),
    onStatus: ({ state }) => states.push(state),
  });
  await until(() => streams.length === 1, "the first stream");
  streams[0].send("7", { event: "SyncError", account_id: "a", error: "rate limited" });
  await until(() => received.length === 1, "the event");
  assert.equal(received[0].type, "SyncError", "a sync failure is an event, not a stream error");
  assert.deepEqual(cursors, ["7"]);

  events.reconnect();
  await until(() => streams.length === 2, "the second stream");
  assert.deepEqual(asked, [null, "7"]);

  events.reconnect({ resume: false });
  await until(() => streams.length === 3, "the third stream");
  assert.deepEqual(asked, [null, "7", null]);
  assert.deepEqual(cursors, ["7", undefined]);

  events.pause();
  down = true;
  streams[2].end();
  await until(() => states.at(-1) === "reconnecting", "the drop");
  await new Promise((resolve) => setTimeout(resolve, 30));
  assert.equal(asked.length, 3, "a paused stream does not reconnect");
  down = false;
  events.resume();
  await until(() => streams.length === 4, "the resumed stream");
  await until(() => states.at(-1) === "connected", "the connection");

  events.close();
  await events.done;
  assert.equal(states[0], "connecting");
  assert.equal(states.at(-1), "closed");
});

test("a followed stream reconnects without its cursor when the mailbox changes", async () => {
  const tracker = createWorkspaceTracker(A);
  const asked = [];
  const streams = [];
  const mxr = client(
    async (_input, init) => {
      asked.push(init.headers.get("last-event-id"));
      const stream = eventStream(tracker.current());
      streams.push(stream);
      return stream.response;
    },
    { workspace: tracker },
  );
  const events = mxr.subscribeEvents({ lastEventId: "9", onEvent() {} });
  await until(() => streams.length === 1, "the first stream");
  tracker.observe(B);
  await until(() => streams.length === 2, "the second stream");
  assert.deepEqual(asked, ["9", null]);
  events.close();
  await events.done;
});

for (const status of [404, 405]) {
  test(`a daemon that answers ${status} to the stream is followed over a WebSocket`, async () => {
    const sockets = [];
    class FakeSocket extends EventTarget {
      constructor(url, protocols) {
        super();
        this.url = url;
        this.protocols = protocols;
        sockets.push(this);
      }
      send() {}
      close() {}
    }
    const received = [];
    const mxr = client(async () => new Response("", { status }), { WebSocket: FakeSocket });
    const events = mxr.subscribeEvents({ onEvent: (event) => received.push(event.type) });
    await until(() => sockets.length === 1, "the socket");
    assert.equal(sockets[0].url, "ws://127.0.0.1:42829/api/v1/events");
    assert.deepEqual(sockets[0].protocols, ["bearer", "t"]);
    sockets[0].dispatchEvent(new Event("open"));
    sockets[0].dispatchEvent(
      new MessageEvent("message", { data: JSON.stringify({ event: "ContactsRefreshed" }) }),
    );
    await until(() => received.length === 1, "the event");
    assert.deepEqual(received, ["ContactsRefreshed"]);
    events.close();
    await events.done;
  });
}
