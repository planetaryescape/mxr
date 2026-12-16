const { mkdtempSync, readFileSync, rmSync, unlinkSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join } = require("node:path");
const { after, beforeEach, test } = require("node:test");
const assert = require("node:assert/strict");
const Module = require("node:module");
const ts = require("typescript");

let activeDataDirectory = mkdtempSync(join(tmpdir(), "mxr-bridge-client-tests-"));
let prefDataDirectory = activeDataDirectory;
const tempDirs = [activeDataDirectory];
const originalFetch = global.fetch;
const originalConfigDir = process.env.MXR_CONFIG_DIR;

function freshDir() {
  const dir = mkdtempSync(join(tmpdir(), "mxr-bridge-client-tests-"));
  tempDirs.push(dir);
  return dir;
}

after(() => {
  global.fetch = originalFetch;
  if (originalConfigDir === undefined) delete process.env.MXR_CONFIG_DIR;
  else process.env.MXR_CONFIG_DIR = originalConfigDir;
  for (const dir of tempDirs) rmSync(dir, { recursive: true, force: true });
});

beforeEach(() => {
  activeDataDirectory = freshDir();
  prefDataDirectory = activeDataDirectory;
  delete process.env.MXR_CONFIG_DIR;
});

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
const SECRET = "a".repeat(64);

function writePaired(dir, origin = "https://mxr.justlivin.life") {
  writeFileSync(
    join(dir, "client-connection.json"),
    JSON.stringify({
      generation: 1,
      selected: {
        origin,
        client_id: "macbook-raycast",
        host_id: "host-1",
        workspace_id: "ws-1",
        recovery_generation: "gen-1",
        mail_secret: SECRET,
        cleanup_secret: "b".repeat(64),
      },
      pending_pairing: null,
      cleanup: [],
    }),
  );
}

test("local unpaired mode keeps existing loopback bridge and webBase behavior", async () => {
  writeFileSync(join(activeDataDirectory, "bridge-port"), "42901");
  writeFileSync(join(activeDataDirectory, "bridge-token"), "local-secret");
  const seen = [];
  global.fetch = async (input, init = {}) => {
    seen.push({ url: String(input), headers: init.headers });
    return Response.json({ ok: true });
  };

  assert.equal(await client.bridgeBase(), "http://127.0.0.1:42901");
  assert.equal(await client.webBase(), "http://mxr.localhost:42901");
  assert.deepEqual(await client.request("/api/v1/admin/ping"), { ok: true });
  assert.equal(seen.length, 1);
  assert.equal(seen[0].url, "http://127.0.0.1:42901/api/v1/admin/ping");
  assert.equal(seen[0].headers.Authorization, "Bearer local-secret");
});

test("paired remote mode routes directly to remote origin with paired bearer when bridge-port is absent", async () => {
  writePaired(activeDataDirectory);
  const seen = [];
  global.fetch = async (input, init = {}) => {
    seen.push({ url: String(input), method: init.method, headers: init.headers });
    return Response.json({ pong: true });
  };

  assert.equal(await client.bridgeBase(), "https://mxr.justlivin.life");
  assert.equal(await client.webBase(), "https://mxr.justlivin.life");
  assert.deepEqual(await client.request("/api/v1/admin/ping"), { pong: true });
  assert.equal(seen.length, 1);
  assert.equal(seen[0].url, "https://mxr.justlivin.life/api/v1/admin/ping");
  assert.equal(seen[0].headers.Authorization, `Bearer macbook-raycast:${SECRET}`);
});

test("paired remote mode uses MXR_CONFIG_DIR when Raycast dataDirectory preference is unset", async () => {
  const envDir = freshDir();
  writePaired(envDir, "https://mail.example.test/");
  prefDataDirectory = "";
  process.env.MXR_CONFIG_DIR = envDir;
  global.fetch = async (input, init = {}) => {
    assert.equal(String(input), "https://mail.example.test/api/v1/mail/mailbox");
    assert.equal(init.headers.Authorization, `Bearer macbook-raycast:${SECRET}`);
    return Response.json({ rows: [] });
  };

  assert.equal(await client.webBase(), "https://mail.example.test");
  assert.deepEqual(await client.request("/api/v1/mail/mailbox"), { rows: [] });
});

test("own-host setup prefers reachable local bridge over paired remote origin", async () => {
  writePaired(activeDataDirectory);
  writeFileSync(join(activeDataDirectory, "bridge-port"), "42902");
  writeFileSync(join(activeDataDirectory, "bridge-token"), "own-host-token");
  const urls = [];
  global.fetch = async (input, init = {}) => {
    const url = String(input);
    urls.push(url);
    if (url === "http://127.0.0.1:42902/api/v1/health") {
      return Response.json({ status: "ok" });
    }
    assert.equal(url, "http://127.0.0.1:42902/api/v1/admin/ping");
    assert.equal(init.headers.Authorization, "Bearer own-host-token");
    return Response.json({ pong: true });
  };

  assert.equal(await client.bridgeBase(), "http://127.0.0.1:42902");
  assert.equal(await client.webBase(), "http://mxr.localhost:42902");
  assert.deepEqual(await client.request("/api/v1/admin/ping"), { pong: true });
  assert.ok(urls.includes("http://127.0.0.1:42902/api/v1/health"));
});

test("paired remote mode falls back to remote origin when stale bridge-port is unreachable", async () => {
  writePaired(activeDataDirectory);
  writeFileSync(join(activeDataDirectory, "bridge-port"), "42903");
  global.fetch = async (input, init = {}) => {
    const url = String(input);
    if (url === "http://127.0.0.1:42903/api/v1/health") {
      throw new TypeError("fetch failed: ECONNREFUSED");
    }
    assert.equal(url, "https://mxr.justlivin.life/api/v1/admin/ping");
    assert.equal(init.headers.Authorization, `Bearer macbook-raycast:${SECRET}`);
    return Response.json({ pong: true });
  };

  assert.equal(await client.bridgeBase(), "https://mxr.justlivin.life");
  assert.equal(await client.webBase(), "https://mxr.justlivin.life");
  assert.deepEqual(await client.request("/api/v1/admin/ping"), { pong: true });
});

test("paired remote 401 reports an actionable mxr connect error instead of local bridge token", async () => {
  writePaired(activeDataDirectory);
  let calls = 0;
  global.fetch = async (input) => {
    calls++;
    assert.equal(String(input), "https://mxr.justlivin.life/api/v1/mail/mailbox");
    return Response.json({ error: "unauthorized", code: "unauthorized" }, { status: 401 });
  };

  await assert.rejects(
    client.request("/api/v1/mail/mailbox"),
    (error) => {
      assert.equal(error.name, "BridgeError");
      assert.equal(error.status, 401);
      assert.match(error.message, /mxr connect/i);
      assert.match(error.message, /approve/i);
      assert.doesNotMatch(error.message, /local bridge token|bridge token/i);
      return true;
    },
  );
  assert.equal(calls, 1);
});

test("unpaired client-connection.json with null selected stays in local mode", async () => {
  writeFileSync(
    join(activeDataDirectory, "client-connection.json"),
    JSON.stringify({ generation: 2, selected: null, pending_pairing: null, cleanup: [] }),
  );
  writeFileSync(join(activeDataDirectory, "bridge-port"), "42904");
  assert.equal(await client.bridgeBase(), "http://127.0.0.1:42904");
  assert.equal(await client.webBase(), "http://mxr.localhost:42904");
  unlinkSync(join(activeDataDirectory, "bridge-port"));
  await assert.rejects(client.bridgeBase(), /Check the mxr data folder/);
});
