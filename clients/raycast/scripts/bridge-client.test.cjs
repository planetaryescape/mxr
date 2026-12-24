const {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  unlinkSync,
  writeFileSync,
} = require("node:fs");
const { tmpdir } = require("node:os");
const { join } = require("node:path");
const { after, beforeEach, test } = require("node:test");
const assert = require("node:assert/strict");
const Module = require("node:module");
const ts = require("typescript");
const { WORKSPACE_PATH, workspaceReply } = require("./workspace-stub.cjs");

let activeDataDirectory = mkdtempSync(join(tmpdir(), "mxr-bridge-client-tests-"));
let prefDataDirectory = activeDataDirectory;
const tempDirs = [activeDataDirectory];
const originalFetch = global.fetch;
const originalConfigDir = process.env.MXR_CONFIG_DIR;
const originalHome = process.env.HOME;

function freshDir() {
  const dir = mkdtempSync(join(tmpdir(), "mxr-bridge-client-tests-"));
  tempDirs.push(dir);
  return dir;
}

require.extensions[".ts"] = (loaded, filename) => {
  const { outputText } = ts.transpileModule(readFileSync(filename, "utf8"), {
    compilerOptions: {
      module: ts.ModuleKind.CommonJS,
      target: ts.ScriptTarget.ES2022,
      esModuleInterop: true,
    },
    fileName: filename,
  });
  loaded._compile(outputText, filename);
};

const originalLoad = Module._load;
Module._load = function (request, parent, isMain) {
  if (request === "@raycast/api") {
    return {
      getPreferenceValues: () => ({ dataDirectory: prefDataDirectory }),
    };
  }
  return originalLoad.call(this, request, parent, isMain);
};

const client = require("../src/bridge/client.ts");
const bridgeBase = () => client.bridge(async (mxr) => mxr.baseUrl);
const request = (path, { method = "GET", ...options } = {}) =>
  client.bridge((mxr) => mxr.request(method.toLowerCase(), path, options), options.signal);
const SECRET = "a".repeat(64);

after(() => {
  global.fetch = originalFetch;
  if (originalConfigDir === undefined) delete process.env.MXR_CONFIG_DIR;
  else process.env.MXR_CONFIG_DIR = originalConfigDir;
  if (originalHome === undefined) delete process.env.HOME;
  else process.env.HOME = originalHome;
  for (const dir of tempDirs) rmSync(dir, { recursive: true, force: true });
});

beforeEach(() => {
  activeDataDirectory = freshDir();
  prefDataDirectory = activeDataDirectory;
  delete process.env.MXR_CONFIG_DIR;
  process.env.HOME = freshDir();
  client.resetSessionTarget();
});

function writePaired(dir, overrides = {}) {
  const { generation = 1, selected: selectedOverrides = {}, ...rest } = overrides;
  writeFileSync(
    join(dir, "client-connection.json"),
    JSON.stringify({
      generation,
      selected: {
        origin: "https://mxr.justlivin.life",
        client_id: "macbook-raycast",
        host_id: "host-1",
        workspace_id: "ws-1",
        recovery_generation: "gen-1",
        capabilities: ["mail_read"],
        mail_secret: SECRET,
        cleanup_secret: "b".repeat(64),
        ...selectedOverrides,
      },
      pending_pairing: null,
      cleanup: [],
      ...rest,
    }),
  );
}

function readyPayload(overrides = {}) {
  return {
    protocol_version: 36,
    min_protocol_version: 35,
    host_id: "host-1",
    client_id: "macbook-raycast",
    workspace: { workspace_id: "ws-1", recovery_generation: "gen-1" },
    capabilities: ["mail_read"],
    accepting_mail: true,
    shutdown_deadline_at: null,
    boot_id: "boot-1",
    web_enabled: true,
    ...overrides,
  };
}

test("local unpaired mode keeps existing loopback bridge and webBase behavior", async () => {
  writeFileSync(join(activeDataDirectory, "bridge-port"), "42901");
  writeFileSync(join(activeDataDirectory, "bridge-token"), "local-secret");
  const seen = [];
  global.fetch = async (input, init = {}) => {
    if (String(input).endsWith(WORKSPACE_PATH)) return workspaceReply();
    seen.push({ url: String(input), headers: init.headers });
    return Response.json({ ok: true });
  };

  assert.equal(await bridgeBase(), "http://127.0.0.1:42901");
  assert.equal(await client.webBase(), "http://mxr.localhost:42901");
  assert.deepEqual(await request("/api/v1/admin/ping"), { ok: true });
  assert.equal(seen.length, 1);
  assert.equal(seen[0].url, "http://127.0.0.1:42901/api/v1/admin/ping");
  assert.equal(seen[0].headers.get("authorization"), "Bearer local-secret");
});

test("paired remote mode verifies remote readiness once and routes requests with paired bearer", async () => {
  writePaired(activeDataDirectory);
  const seen = [];
  global.fetch = async (input, init = {}) => {
    const url = String(input);
    seen.push({ url, method: init.method, headers: init.headers });
    if (url === "https://mxr.justlivin.life/api/v1/remote/ready") {
      return Response.json(readyPayload());
    }
    return Response.json({ pong: true });
  };

  assert.equal(await bridgeBase(), "https://mxr.justlivin.life");
  assert.equal(await client.webBase(), "https://mxr.justlivin.life");
  assert.deepEqual(await request("/api/v1/admin/ping"), { pong: true });
  assert.deepEqual(await request("/api/v1/mail/mailbox"), { pong: true });
  assert.deepEqual(
    seen.map((entry) => entry.url),
    [
      "https://mxr.justlivin.life/api/v1/remote/ready",
      "https://mxr.justlivin.life/api/v1/admin/ping",
      "https://mxr.justlivin.life/api/v1/mail/mailbox",
    ],
  );
  for (const entry of seen) {
    assert.equal(entry.headers.get("authorization"), `Bearer macbook-raycast:${SECRET}`);
  }
});

test("paired remote mode uses MXR_CONFIG_DIR when Raycast dataDirectory preference is unset", async () => {
  const envDir = freshDir();
  writePaired(envDir, { selected: { origin: "https://mail.example.test/" } });
  prefDataDirectory = "";
  process.env.MXR_CONFIG_DIR = envDir;
  global.fetch = async (input, init = {}) => {
    const url = String(input);
    assert.equal(init.headers.get("authorization"), `Bearer macbook-raycast:${SECRET}`);
    if (url === "https://mail.example.test/api/v1/remote/ready") {
      return Response.json(readyPayload());
    }
    assert.equal(url, "https://mail.example.test/api/v1/mail/mailbox");
    return Response.json({ rows: [] });
  };

  assert.equal(await client.webBase(), "https://mail.example.test");
  assert.deepEqual(await request("/api/v1/mail/mailbox"), { rows: [] });
});

test("own-host setup uses local bridge only when workspace identity matches and never flips to remote", async () => {
  writePaired(activeDataDirectory);
  writeFileSync(join(activeDataDirectory, "bridge-port"), "42902");
  writeFileSync(join(activeDataDirectory, "bridge-token"), "own-host-token");
  let localDown = false;
  const urls = [];
  const seenHeaders = [];
  global.fetch = async (input, init = {}) => {
    const url = String(input);
    urls.push(url);
    assert.ok(url.startsWith("http://127.0.0.1:42902/"), `unexpected remote call ${url}`);
    if (localDown) throw new TypeError("fetch failed: ECONNREFUSED");
    assert.equal(init.headers.get("authorization"), "Bearer own-host-token");
    if (url === "http://127.0.0.1:42902/api/v1/mail/archive-operations/workspace") {
      return Response.json({
        kind: "ArchiveWorkspace",
        workspace: { workspace_id: "ws-1", recovery_generation: "gen-1" },
      });
    }
    seenHeaders.push(init.headers);
    assert.equal(url, "http://127.0.0.1:42902/api/v1/admin/ping");
    return Response.json({ pong: true });
  };

  assert.equal(await bridgeBase(), "http://127.0.0.1:42902");
  assert.equal(await client.webBase(), "http://mxr.localhost:42902");
  assert.deepEqual(await request("/api/v1/admin/ping"), { pong: true });
  assert.deepEqual(
    await request("/api/v1/admin/ping", {
      headers: { "x-mxr-workspace": '{"workspace_id":"explicit","recovery_generation":"exp"}' },
    }),
    { pong: true },
  );
  assert.equal(
    seenHeaders[0].get("x-mxr-workspace"),
    JSON.stringify({ workspace_id: "ws-1", recovery_generation: "gen-1" }),
  );
  assert.equal(
    seenHeaders[1].get("x-mxr-workspace"),
    '{"workspace_id":"explicit","recovery_generation":"exp"}',
  );
  assert.deepEqual(urls, [
    "http://127.0.0.1:42902/api/v1/mail/archive-operations/workspace",
    "http://127.0.0.1:42902/api/v1/admin/ping",
    "http://127.0.0.1:42902/api/v1/admin/ping",
  ]);

  localDown = true;
  await assert.rejects(request("/api/v1/admin/ping"), (error) => {
    assert.equal(error.name, "BridgeError");
    assert.match(error.message, /own mxr daemon/i);
    return true;
  });
});

test("healthy unrelated local daemon never overrides the selected remote mailbox", async () => {
  writePaired(activeDataDirectory);
  writeFileSync(join(activeDataDirectory, "bridge-port"), "42905");
  writeFileSync(join(activeDataDirectory, "bridge-token"), "unrelated-local-token");
  const urls = [];
  global.fetch = async (input, init = {}) => {
    const url = String(input);
    urls.push(url);
    if (url === "http://127.0.0.1:42905/api/v1/mail/archive-operations/workspace") {
      return Response.json({
        kind: "ArchiveWorkspace",
        workspace: { workspace_id: "ws-other-mac", recovery_generation: "gen-other" },
      });
    }
    if (url === "https://mxr.justlivin.life/api/v1/remote/ready") {
      assert.equal(init.headers.get("authorization"), `Bearer macbook-raycast:${SECRET}`);
      return Response.json(readyPayload());
    }
    assert.equal(url, "https://mxr.justlivin.life/api/v1/mail/mailbox");
    assert.equal(init.headers.get("authorization"), `Bearer macbook-raycast:${SECRET}`);
    return Response.json({ rows: ["remote-mail"] });
  };

  assert.equal(await bridgeBase(), "https://mxr.justlivin.life");
  assert.equal(await client.webBase(), "https://mxr.justlivin.life");
  assert.deepEqual(await request("/api/v1/mail/mailbox"), { rows: ["remote-mail"] });
  assert.deepEqual(urls, [
    "http://127.0.0.1:42905/api/v1/mail/archive-operations/workspace",
    "https://mxr.justlivin.life/api/v1/remote/ready",
    "https://mxr.justlivin.life/api/v1/mail/mailbox",
  ]);
});

test("local daemon with matching workspace but different recovery generation leaves remote selected", async () => {
  writePaired(activeDataDirectory);
  writeFileSync(join(activeDataDirectory, "bridge-port"), "42906");
  writeFileSync(join(activeDataDirectory, "bridge-token"), "restored-local-token");
  global.fetch = async (input) => {
    const url = String(input);
    if (url === "http://127.0.0.1:42906/api/v1/mail/archive-operations/workspace") {
      return Response.json({
        kind: "ArchiveWorkspace",
        workspace: { workspace_id: "ws-1", recovery_generation: "restored-gen" },
      });
    }
    if (url === "https://mxr.justlivin.life/api/v1/remote/ready") {
      return Response.json(readyPayload());
    }
    return Response.json({ ok: true });
  };

  assert.equal(await bridgeBase(), "https://mxr.justlivin.life");
  assert.deepEqual(await request("/api/v1/admin/ping"), { ok: true });
});

test("paired remote mode falls back to remote when stale bridge-port is unreachable and stays pinned", async () => {
  writePaired(activeDataDirectory);
  writeFileSync(join(activeDataDirectory, "bridge-port"), "42903");
  writeFileSync(join(activeDataDirectory, "bridge-token"), "stale-token");
  let localProbeCount = 0;
  global.fetch = async (input, init = {}) => {
    const url = String(input);
    if (url.startsWith("http://127.0.0.1:42903/")) {
      localProbeCount++;
      throw new TypeError("fetch failed: ECONNREFUSED");
    }
    if (url === "https://mxr.justlivin.life/api/v1/remote/ready") {
      return Response.json(readyPayload());
    }
    assert.equal(url, "https://mxr.justlivin.life/api/v1/admin/ping");
    assert.equal(init.headers.get("authorization"), `Bearer macbook-raycast:${SECRET}`);
    return Response.json({ pong: true });
  };

  assert.equal(await bridgeBase(), "https://mxr.justlivin.life");
  assert.equal(await client.webBase(), "https://mxr.justlivin.life");
  assert.deepEqual(await request("/api/v1/admin/ping"), { pong: true });
  assert.deepEqual(await request("/api/v1/admin/ping"), { pong: true });
  assert.equal(localProbeCount, 1);
});

test("older host without /api/v1/remote/ready falls back to workspace verification", async () => {
  writePaired(activeDataDirectory);
  const urls = [];
  global.fetch = async (input) => {
    const url = String(input);
    urls.push(url);
    if (url === "https://mxr.justlivin.life/api/v1/remote/ready") {
      return new Response("", { status: 404 });
    }
    if (url === "https://mxr.justlivin.life/api/v1/mail/archive-operations/workspace") {
      return Response.json({
        kind: "ArchiveWorkspace",
        workspace: { workspace_id: "ws-1", recovery_generation: "gen-1" },
      });
    }
    return Response.json({ rows: [] });
  };

  assert.deepEqual(await request("/api/v1/mail/mailbox"), { rows: [] });
  assert.deepEqual(urls, [
    "https://mxr.justlivin.life/api/v1/remote/ready",
    "https://mxr.justlivin.life/api/v1/mail/archive-operations/workspace",
    "https://mxr.justlivin.life/api/v1/mail/mailbox",
  ]);
});

test("older bare gateway returning 404 on workspace reports actionable --public-origin error", async () => {
  writePaired(activeDataDirectory);
  global.fetch = async () => new Response("", { status: 404 });

  await assert.rejects(request("/api/v1/mail/mailbox"), (error) => {
    assert.equal(error.name, "BridgeError");
    assert.equal(error.status, 404);
    assert.equal(error.code, "remote_http_unavailable");
    assert.equal(error.remote, true);
    assert.match(error.message, /--public-origin/);
    return true;
  });
});

test("paired remote 401 reports an actionable revoked/expired mxr connect error", async () => {
  writePaired(activeDataDirectory);
  let calls = 0;
  global.fetch = async (input) => {
    calls++;
    assert.equal(String(input), "https://mxr.justlivin.life/api/v1/remote/ready");
    return Response.json({ error: "unauthorized", code: "unauthorized" }, { status: 401 });
  };

  await assert.rejects(request("/api/v1/mail/mailbox"), (error) => {
    assert.equal(error.name, "BridgeError");
    assert.equal(error.status, 401);
    assert.equal(error.code, "remote_unauthorized");
    assert.equal(error.remote, true);
    assert.match(error.message, /revoked or expired/i);
    assert.match(error.message, /mxr connect/i);
    assert.doesNotMatch(error.message, /local bridge token|bridge token/i);
    return true;
  });
  assert.equal(calls, 1);
});

test("remote workspace or grant mismatch is rejected before mail requests", async () => {
  writePaired(activeDataDirectory);
  const urls = [];
  global.fetch = async (input) => {
    const url = String(input);
    urls.push(url);
    return Response.json(
      readyPayload({
        workspace: { workspace_id: "ws-1", recovery_generation: "restored-on-host" },
      }),
    );
  };

  await assert.rejects(request("/api/v1/mail/mailbox"), (error) => {
    assert.equal(error.name, "BridgeError");
    assert.equal(error.code, "remote_mismatch");
    assert.equal(error.remote, true);
    assert.match(error.message, /mxr connect/i);
    return true;
  });
  assert.deepEqual(urls, ["https://mxr.justlivin.life/api/v1/remote/ready"]);
});

test("draining remote host reports actionable stopping error", async () => {
  writePaired(activeDataDirectory);
  global.fetch = async () => Response.json(readyPayload({ accepting_mail: false }));

  await assert.rejects(request("/api/v1/mail/mailbox"), (error) => {
    assert.equal(error.name, "BridgeError");
    assert.equal(error.code, "remote_stopping");
    assert.equal(error.remote, true);
    assert.match(error.message, /stopping/i);
    return true;
  });
});

test("read-only remote grant denial preserves the missing permission flag from the daemon", async () => {
  writePaired(activeDataDirectory);
  global.fetch = async (input) => {
    const url = String(input);
    if (url === "https://mxr.justlivin.life/api/v1/remote/ready") {
      return Response.json(readyPayload());
    }
    return Response.json(
      {
        error:
          "Remote operation `sync_all` needs a host-approved grant this connection lacks; pair again with mxr connect <host> --allow-triage and approve it on the host",
        code: "auth",
      },
      { status: 502 },
    );
  };

  await assert.rejects(request("/api/v1/mail/sync/all", { method: "POST" }), (error) => {
    assert.equal(error.name, "BridgeError");
    assert.equal(error.remote, true);
    assert.match(error.message, /--allow-triage/);
    return true;
  });
});

test("invalid client-connection.json fails loudly and never falls back to local bridge", async () => {
  writeFileSync(join(activeDataDirectory, "bridge-port"), "42907");
  writeFileSync(join(activeDataDirectory, "client-connection.json"), "{not-valid-json");
  let called = false;
  global.fetch = async () => {
    called = true;
    return Response.json({ ok: true });
  };

  await assert.rejects(request("/api/v1/mail/mailbox"), (error) => {
    assert.equal(error.name, "BridgeError");
    assert.equal(error.code, "invalid_connection_state");
    assert.match(error.message, /mxr connect --status/);
    return true;
  });
  assert.equal(called, false);
});

test("switching connections mid-session rejects requests instead of mixing workspaces", async () => {
  writePaired(activeDataDirectory, { generation: 1 });
  global.fetch = async (input) => {
    const url = String(input);
    if (url === "https://mxr.justlivin.life/api/v1/remote/ready") {
      return Response.json(readyPayload());
    }
    return Response.json({ rows: ["first-workspace"] });
  };

  assert.deepEqual(await request("/api/v1/mail/mailbox"), { rows: ["first-workspace"] });

  writePaired(activeDataDirectory, {
    generation: 2,
    selected: { origin: "https://other.justlivin.life", workspace_id: "ws-2" },
  });

  await assert.rejects(request("/api/v1/mail/mailbox"), (error) => {
    assert.equal(error.name, "BridgeError");
    assert.equal(error.code, "selection_changed");
    assert.equal(error.message, client.SELECTION_CHANGED_MESSAGE);
    return true;
  });
});

test("switching from local to remote mid-session rejects requests until reopened", async () => {
  writeFileSync(join(activeDataDirectory, "bridge-port"), "42908");
  writeFileSync(join(activeDataDirectory, "bridge-token"), "local-token");
  global.fetch = async (input) =>
    String(input).endsWith(WORKSPACE_PATH) ? workspaceReply() : Response.json({ ok: true });

  assert.deepEqual(await request("/api/v1/admin/ping"), { ok: true });
  writePaired(activeDataDirectory, { generation: 1 });

  await assert.rejects(request("/api/v1/admin/ping"), (error) => {
    assert.equal(error.name, "BridgeError");
    assert.equal(error.code, "selection_changed");
    return true;
  });
});

test("unpaired client-connection.json with null selected stays in local mode and stays pinned", async () => {
  writeFileSync(
    join(activeDataDirectory, "client-connection.json"),
    JSON.stringify({ generation: 2, selected: null, pending_pairing: null, cleanup: [] }),
  );
  writeFileSync(join(activeDataDirectory, "bridge-port"), "42904");
  global.fetch = async () => workspaceReply();
  assert.equal(await bridgeBase(), "http://127.0.0.1:42904");
  assert.equal(await client.webBase(), "http://mxr.localhost:42904");
  writeFileSync(join(activeDataDirectory, "bridge-port"), "42999");
  assert.equal(await bridgeBase(), "http://127.0.0.1:42904");
  client.resetSessionTarget();
  unlinkSync(join(activeDataDirectory, "bridge-port"));
  await assert.rejects(bridgeBase(), /Check the mxr data folder/);
});

test("bare remote gateway with web_enabled false hides webBase so Open in mxr is disabled", async () => {
  writePaired(activeDataDirectory);
  global.fetch = async (input) => {
    const url = String(input);
    if (url === "https://mxr.justlivin.life/api/v1/remote/ready") {
      return Response.json(readyPayload({ web_enabled: false }));
    }
    return Response.json({ rows: [] });
  };

  assert.equal(await client.webBase(), undefined);
  assert.deepEqual(await request("/api/v1/mail/mailbox"), { rows: [] });
});

test("null readiness JSON returns remote_incompatible BridgeError instead of TypeError", async () => {
  writePaired(activeDataDirectory);
  global.fetch = async () =>
    new Response("null", { status: 200, headers: { "content-type": "application/json" } });

  await assert.rejects(request("/api/v1/mail/mailbox"), (error) => {
    assert.equal(error.name, "BridgeError");
    assert.equal(error.code, "remote_incompatible");
    assert.equal(error.remote, true);
    return true;
  });
});

test("selection change while remote readiness is in flight prevents dispatching the follow-up request", async () => {
  writePaired(activeDataDirectory, { generation: 1 });
  const dispatched = [];
  global.fetch = async (input) => {
    const url = String(input);
    dispatched.push(url);
    if (url === "https://mxr.justlivin.life/api/v1/remote/ready") {
      writePaired(activeDataDirectory, {
        generation: 2,
        selected: { origin: "https://other.justlivin.life", workspace_id: "ws-2" },
      });
      return Response.json(readyPayload());
    }
    return Response.json({ results: [] });
  };

  await assert.rejects(request("/api/v1/mail/sync/all", { method: "POST" }), (error) => {
    assert.equal(error.name, "BridgeError");
    assert.equal(error.code, "selection_changed");
    return true;
  });
  assert.deepEqual(dispatched, ["https://mxr.justlivin.life/api/v1/remote/ready"]);
});

test("caller abort signal stops waiting on a slow shared readiness probe without breaking another caller", async () => {
  writePaired(activeDataDirectory);
  const gate = Promise.withResolvers();
  let readyCalls = 0;
  global.fetch = async (input) => {
    const url = String(input);
    if (url === "https://mxr.justlivin.life/api/v1/remote/ready") {
      readyCalls++;
      await gate.promise;
      return Response.json(readyPayload());
    }
    return Response.json({ ok: true });
  };

  const controller = new AbortController();
  const fastAbort = request("/api/v1/mail/now", { signal: controller.signal });
  const patient = request("/api/v1/admin/ping");
  await new Promise((resolve) => setTimeout(resolve, 10));
  controller.abort();

  await assert.rejects(fastAbort, { name: "AbortError" });
  gate.resolve();
  assert.deepEqual(await patient, { ok: true });
  assert.equal(readyCalls, 1);
});

test("MXR_CONFIG_DIR without bridge-port or saved remote fails instead of falling back to port 42829", async () => {
  const envDir = freshDir();
  prefDataDirectory = "";
  process.env.MXR_CONFIG_DIR = envDir;
  let fetched = false;
  global.fetch = async () => {
    fetched = true;
    return Response.json({ ok: true });
  };

  await assert.rejects(request("/api/v1/mail/mailbox"), (error) => {
    assert.equal(error.name, "BridgeError");
    assert.equal(error.code, "invalid_data_directory");
    assert.match(error.message, /MXR_CONFIG_DIR/);
    return true;
  });
  assert.equal(fetched, false);
});

function writeProfile(dir, port) {
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "bridge-port"), String(port));
  writeFileSync(join(dir, "bridge-token"), `token-${port}`);
}

test("an empty data directory uses Application Support", async () => {
  prefDataDirectory = "";
  writeProfile(join(process.env.HOME, "Library", "Application Support", "mxr"), 42910);
  writeProfile(join(process.env.HOME, ".config", "mxr"), 42911);
  global.fetch = async () => workspaceReply();

  assert.equal(await bridgeBase(), "http://127.0.0.1:42910");
});

test("an empty data directory never reaches the ~/.config profile when Application Support has no daemon", async () => {
  prefDataDirectory = "";
  writeProfile(join(process.env.HOME, ".config", "mxr"), 42911);
  const urls = [];
  global.fetch = async (input) => {
    urls.push(String(input));
    return workspaceReply();
  };

  await assert.rejects(bridgeBase(), (error) => {
    assert.equal(error.name, "BridgeError");
    assert.equal(error.code, "local_unreachable");
    assert.match(error.message, /mxr is not running/);
    return true;
  });
  assert.deepEqual(urls, []);
});

test("requests waiting on a connection stop when the data directory changes", async () => {
  writeProfile(activeDataDirectory, 42912);
  const other = freshDir();
  writeProfile(other, 42913);
  const gate = Promise.withResolvers();
  const connecting = Promise.withResolvers();
  const urls = [];
  global.fetch = async (input) => {
    const url = String(input);
    urls.push(url);
    if (url.endsWith(WORKSPACE_PATH)) {
      connecting.resolve();
      await gate.promise;
      return workspaceReply();
    }
    return Response.json({ ok: true });
  };

  const before = request("/api/v1/mail/sync/all", { method: "POST" });
  await connecting.promise;
  prefDataDirectory = other;
  const after = request("/api/v1/mail/sync/all", { method: "POST" });
  const rejections = Promise.all(
    [before, after].map((pending) => assert.rejects(pending, { code: "selection_changed" })),
  );
  gate.resolve();
  await rejections;
  assert.deepEqual(urls, [`http://127.0.0.1:42912${WORKSPACE_PATH}`]);
});

test("a local daemon that changes mailbox under an open command asks for a restart", async () => {
  writeFileSync(join(activeDataDirectory, "bridge-port"), "42909");
  writeFileSync(join(activeDataDirectory, "bridge-token"), "local-token");
  let actual = { workspace_id: "ws-1", recovery_generation: "gen-1" };
  global.fetch = async (input) => {
    if (String(input).endsWith(WORKSPACE_PATH)) return workspaceReply(actual);
    return Response.json(
      { error: "This draft belongs to another workspace.", code: "workspace_conflict" },
      { status: 409, headers: { "x-mxr-workspace": JSON.stringify(actual) } },
    );
  };

  await assert.rejects(request("/api/v1/mail/drafts"), {
    code: "workspace_conflict",
    message: "This draft belongs to another workspace.",
  });

  actual = { workspace_id: "ws-1", recovery_generation: "restored" };
  await assert.rejects(request("/api/v1/mail/mailbox"), {
    code: "selection_changed",
    message: client.SELECTION_CHANGED_MESSAGE,
  });
});
