import assert from "node:assert/strict";
import { mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, test } from "node:test";

import { MxrConnectionError, connectMxr } from "../dist/node.js";

const SECRET = "a".repeat(64);
const HOST = "https://host.example.test";
const WORKSPACE = { workspace_id: "ws-1", recovery_generation: "gen-1" };
const HEADER = JSON.stringify(WORKSPACE);
const WORKSPACE_PATH = "/api/v1/mail/archive-operations/workspace";

let dir;
beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "mxr-connect-"));
});
afterEach(() => rmSync(dir, { recursive: true, force: true }));

function select(selected = {}, generation = 1) {
  writeFileSync(
    join(dir, "client-connection.json"),
    JSON.stringify({
      generation,
      selected: selected && {
        origin: HOST,
        client_id: "laptop",
        host_id: "host-1",
        ...WORKSPACE,
        capabilities: ["mail_read"],
        mail_secret: SECRET,
        ...selected,
      },
      cleanup: [],
    }),
  );
}

function startLocal(port = "43123") {
  writeFileSync(join(dir, "bridge-port"), port);
  writeFileSync(join(dir, "bridge-token"), "local-token");
}

const ready = (overrides = {}) => ({
  protocol_version: 36,
  host_id: "host-1",
  client_id: "laptop",
  workspace: WORKSPACE,
  capabilities: ["mail_read", "mail_send"],
  accepting_mail: true,
  web_enabled: true,
  ...overrides,
});

function bridge(routes) {
  const seen = [];
  const fetch = async (input, init = {}) => {
    const url = new URL(input);
    seen.push({
      url: `${url.origin}${url.pathname}`,
      auth: init.headers?.get?.("authorization"),
      workspace: init.headers?.get?.("x-mxr-workspace"),
    });
    init.signal?.throwIfAborted();
    const reply = routes[`${url.origin}${url.pathname}`] ?? routes[url.origin];
    if (reply === undefined) throw new TypeError("ECONNREFUSED");
    const value = typeof reply === "function" ? await reply(init) : reply;
    if (!(value instanceof Response)) return Response.json(value);
    return value === reply ? value.clone() : value;
  };
  return { seen, fetch };
}

const connect = (fetch, options = {}) =>
  connectMxr({ configDir: dir, env: {}, fetch, retry: { maxRetries: 0 }, ...options });

const LOCAL = "http://127.0.0.1:43123";

test("without a pairing it opens the local daemon and binds its workspace", async () => {
  startLocal();
  const { seen, fetch } = bridge({ [LOCAL + WORKSPACE_PATH]: { workspace: WORKSPACE }, [LOCAL]: {} });
  const mxr = await connect(fetch);
  assert.equal(mxr.kind, "local");
  assert.equal(mxr.ownHost, false);
  assert.equal(mxr.webUrl, "http://mxr.localhost:43123");
  assert.equal(mxr.capabilities, undefined);
  assert.deepEqual(mxr.workspace, WORKSPACE);
  await mxr.client.get("/api/v1/mail/drafts");
  assert.deepEqual(seen, [
    { url: LOCAL + WORKSPACE_PATH, auth: "Bearer local-token", workspace: null },
    { url: `${LOCAL}/api/v1/mail/drafts`, auth: "Bearer local-token", workspace: HEADER },
  ]);
});

test("a pairing opens the remote host and never the local mailbox beside it", async () => {
  select();
  startLocal();
  const other = { workspace_id: "ws-other", recovery_generation: "gen-1" };
  const { seen, fetch } = bridge({
    [LOCAL + WORKSPACE_PATH]: { workspace: other },
    [`${HOST}/api/v1/remote/ready`]: ready(),
    [HOST]: {},
  });
  const mxr = await connect(fetch);
  assert.equal(mxr.kind, "remote");
  assert.equal(mxr.webUrl, HOST);
  assert.deepEqual(mxr.capabilities, ["mail_read", "mail_send"]);
  await mxr.client.get("/api/v1/admin/status");
  assert.deepEqual(seen.at(-1), {
    url: `${HOST}/api/v1/admin/status`,
    auth: `Bearer laptop:${SECRET}`,
    workspace: HEADER,
  });
  assert.equal(seen.filter(({ url }) => url.startsWith(LOCAL)).length, 1);
});

test("on the host itself it uses the local daemon and stays there when that daemon stops", async () => {
  select();
  startLocal();
  const routes = { [LOCAL + WORKSPACE_PATH]: { workspace: WORKSPACE }, [LOCAL]: {} };
  const { seen, fetch } = bridge(routes);
  const mxr = await connect(fetch);
  assert.equal(mxr.kind, "local");
  assert.equal(mxr.ownHost, true);
  delete routes[LOCAL];
  await assert.rejects(mxr.client.get("/api/v1/admin/status"), { code: "network_error" });
  assert.ok(seen.every(({ url }) => url.startsWith(LOCAL)));
});

test("an older host without the readiness route is checked by its workspace", async () => {
  select();
  const missing = new Response("", { status: 404 });
  const routes = {
    [`${HOST}/api/v1/remote/ready`]: missing,
    [HOST + WORKSPACE_PATH]: { workspace: WORKSPACE },
  };
  const mxr = await connect(bridge(routes).fetch);
  assert.deepEqual(mxr.capabilities, ["mail_read"]);

  routes[HOST + WORKSPACE_PATH] = { workspace: { ...WORKSPACE, recovery_generation: "new" } };
  await assert.rejects(connect(bridge(routes).fetch), { code: "remote_mismatch" });
  routes[HOST + WORKSPACE_PATH] = missing;
  await assert.rejects(connect(bridge(routes).fetch), { code: "remote_http_unavailable" });
});

test("each failed remote check has its own code and names the target", async () => {
  select();
  const json = (body, status) => Response.json(body, { status });
  const cases = [
    ["remote_mismatch", ready({ host_id: "host-2" })],
    ["remote_mismatch", ready({ client_id: "someone-else" })],
    ["remote_mismatch", ready({ capabilities: [] })],
    ["remote_mismatch", ready({ workspace: { ...WORKSPACE, workspace_id: "ws-2" } })],
    ["remote_stopping", ready({ accepting_mail: false })],
    ["remote_stopping", new Response("", { status: 503 })],
    ["remote_incompatible", ready({ protocol_version: "new" })],
    ["remote_incompatible", new Response("null", { headers: { "content-type": "application/json" } })],
    ["remote_incompatible", new Response("<html>", { headers: { "content-type": "text/html" } })],
    ["unauthorized", json({ error: "revoked", code: "unauthorized" }, 401)],
    ["request_failed", json({ error: "no", code: "remote_grant_required" }, 403)],
    ["unreachable", () => Promise.reject(new TypeError("ECONNREFUSED"))],
  ];
  for (const [code, reply] of cases) {
    const { fetch } = bridge({ [`${HOST}/api/v1/remote/ready`]: reply });
    await assert.rejects(connect(fetch), (error) => {
      assert.ok(error instanceof MxrConnectionError, String(error));
      assert.equal(error.code, code);
      assert.equal(error.target, "remote");
      assert.doesNotMatch(error.message, new RegExp(SECRET));
      return true;
    });
  }
});

test("invalid saved state stops the connection before any request", async () => {
  startLocal();
  const { seen, fetch } = bridge({ [LOCAL]: { workspace: WORKSPACE } });
  const invalid = { code: "invalid_connection_state" };
  const path = join(dir, "client-connection.json");
  for (const raw of ["{not json", "[]", '{"generation":-1}', '{"generation":1,"selected":"x"}']) {
    writeFileSync(path, raw);
    await assert.rejects(connect(fetch), invalid, raw);
  }
  for (const selected of [
    { origin: "http://host.example.test" },
    { origin: `${HOST}/path` },
    { origin: "not a url" },
    { client_id: "a:b" },
    { mail_secret: "short" },
    { host_id: 4 },
    { capabilities: "mail_read" },
  ]) {
    select(selected);
    await assert.rejects(connect(fetch), invalid, JSON.stringify(selected));
  }
  if (process.platform !== "win32") {
    rmSync(path);
    symlinkSync(join(dir, "bridge-port"), path);
    await assert.rejects(connect(fetch), invalid);
  }
  assert.deepEqual(seen, []);
});

test("selecting another mailbox stops calls and event streams on the old one", async () => {
  select();
  let push;
  const body = new ReadableStream({
    start: (controller) => {
      push = (text) => controller.enqueue(new TextEncoder().encode(text));
    },
  });
  const { seen, fetch } = bridge({
    [`${HOST}/api/v1/remote/ready`]: ready(),
    [`${HOST}/api/v1/events/stream`]: () =>
      new Response(body, { headers: { "content-type": "text/event-stream" } }),
    [HOST]: {},
  });
  const mxr = await connect(fetch);
  await mxr.assertCurrent();

  const opened = Promise.withResolvers();
  const events = [];
  const reading = (async () => {
    for await (const event of mxr.client.events({ onConnected: opened.resolve })) {
      events.push(event.type);
    }
  })();
  await opened.promise;
  select({ origin: "https://other.example.test" }, 2);
  push('data: {"event":"SyncCompleted","account_id":"a","messages_synced":1}\n\n');

  const changed = { code: "selection_changed", target: "remote" };
  await assert.rejects(reading, changed);
  assert.deepEqual(events, []);
  const before = seen.length;
  await assert.rejects(mxr.client.post("/api/v1/mail/sync/all"), changed);
  await assert.rejects(mxr.assertCurrent(), changed);
  assert.equal(seen.length, before);
  assert.equal(seen.at(-1).workspace, HEADER);
});

test("a first pairing changes the selection, an empty state file does not", async () => {
  startLocal();
  const { fetch } = bridge({ [LOCAL + WORKSPACE_PATH]: { workspace: WORKSPACE }, [LOCAL]: {} });
  const mxr = await connect(fetch);
  select(null, 0);
  await mxr.client.get("/api/v1/admin/status");
  select({}, 1);
  await assert.rejects(mxr.client.get("/api/v1/admin/status"), {
    code: "selection_changed",
    target: "local",
  });
});

test("a selection change while the host answers fails the connection", async () => {
  select();
  const { fetch } = bridge({
    [`${HOST}/api/v1/remote/ready`]: () => {
      select({ workspace_id: "ws-2" }, 2);
      return ready();
    },
  });
  await assert.rejects(connect(fetch), { code: "selection_changed" });
});

test("an explicit bridge URL or port file ignores the pairing", async () => {
  select();
  startLocal();
  const { seen, fetch } = bridge({ [LOCAL]: { workspace: WORKSPACE } });
  const url = await connectMxr({ env: { MXR_CONFIG_DIR: dir, MXR_BRIDGE_URL: LOCAL }, fetch });
  assert.equal(url.kind, "local");
  const port = await connect(fetch, { bridgePortPath: join(dir, "bridge-port") });
  assert.equal(port.kind, "local");
  assert.ok(seen.every((entry) => entry.url.startsWith(LOCAL)));
});

test("a missing port and a stopped daemon are separate failures, and the caller can cancel", async () => {
  await assert.rejects(connect(bridge({}).fetch), { code: "bridge_port_not_found", target: "local" });
  startLocal();
  await assert.rejects(connect(bridge({}).fetch), { code: "unreachable", target: "local" });

  const controller = new AbortController();
  const { fetch } = bridge({
    [LOCAL]: ({ signal }) =>
      new Promise((_, reject) => {
        signal.addEventListener("abort", () => reject(signal.reason));
        controller.abort();
      }),
  });
  await assert.rejects(connect(fetch, { signal: controller.signal }), { name: "AbortError" });
});
