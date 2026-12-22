import assert from "node:assert/strict";
import { createServer } from "node:http";
import { chmodSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import {
  createLocalMxrClient,
  defaultBridgeConfigDirs,
  discoverLocalBridge,
  readBridgePort,
  readBridgePortSync,
  readBridgeToken,
  resolveLocalBridgeUrlSync,
} from "../dist/node.js";

test("discoverLocalBridge reads port and token files from explicit configDir", async () => {
  const dir = mkdtempSync(join(tmpdir(), "mxr-client-node-"));
  try {
    writeFileSync(join(dir, "bridge-port"), "43123\n");
    writeFileSync(join(dir, "bridge-token"), "disk-token-123\n", { mode: 0o600 });

    assert.equal(await readBridgePort(dir), 43123);
    assert.equal(readBridgePortSync(dir), 43123);
    assert.equal(await readBridgeToken(dir, { strictPermissions: true }), "disk-token-123");
    assert.equal(resolveLocalBridgeUrlSync({ configDir: dir, env: {} }), "http://127.0.0.1:43123");

    const discovered = await discoverLocalBridge({ configDir: dir, env: {} });
    assert.equal(discovered.baseUrl, "http://127.0.0.1:43123");
    assert.equal(discovered.port, 43123);
    assert.equal(discovered.token, "disk-token-123");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("createLocalMxrClient recovers from a stale bridge-token file on 401 via live loopback server", async () => {
  const dir = mkdtempSync(join(tmpdir(), "mxr-client-rotate-"));
  let currentToken = "fresh-daemon-token";
  let authAttempts = 0;

  const server = createServer((req, res) => {
    if (req.url === "/api/v1/auth/local-token") {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ token: currentToken }));
      return;
    }
    if (req.url === "/api/v1/admin/status") {
      authAttempts += 1;
      if (req.headers.authorization !== `Bearer ${currentToken}`) {
        res.writeHead(401, { "content-type": "application/json" });
        res.end(JSON.stringify({ error: "stale token", code: "unauthorized" }));
        return;
      }
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ ok: true }));
      return;
    }
    res.writeHead(404);
    res.end();
  });

  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();

  try {
    writeFileSync(join(dir, "bridge-port"), `${port}\n`);
    writeFileSync(join(dir, "bridge-token"), "stale-token-on-disk\n");

    const client = await createLocalMxrClient({ configDir: dir, env: {} });
    const status = await client.get("/api/v1/admin/status");
    assert.deepEqual(status, { ok: true });
    assert.equal(authAttempts, 2);

    currentToken = "rotated-on-disk-token";
    writeFileSync(join(dir, "bridge-token"), `${currentToken}\n`);
    const status2 = await client.get("/api/v1/admin/status");
    assert.deepEqual(status2, { ok: true });
    assert.equal(authAttempts, 4);
  } finally {
    server.closeAllConnections?.();
    await new Promise((resolve) => server.close(resolve));
    rmSync(dir, { recursive: true, force: true });
  }
});

test("security: MXR_BRIDGE_URL never leaks local disk token and explicit overrides never fall back to prod dirs", async () => {
  const dir = mkdtempSync(join(tmpdir(), "mxr-client-sec-"));
  try {
    writeFileSync(join(dir, "bridge-port"), "43123\n");
    writeFileSync(join(dir, "bridge-token"), "super-secret-local-token\n");

    const remote = await discoverLocalBridge({
      env: { MXR_BRIDGE_URL: "https://mail.example.com:8443" },
      homeDir: dir,
    });
    assert.equal(remote.baseUrl, "https://mail.example.com:8443");
    assert.equal(remote.port, 8443);
    assert.equal(remote.token, undefined);

    await assert.rejects(
      discoverLocalBridge({
        bridgePortPath: join(dir, "does-not-exist-port"),
        bridgeTokenPath: join(dir, "does-not-exist-token"),
        env: {},
        homeDir: dir,
      }),
      { code: "bridge_port_not_found" },
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("security: rejects symlinked control files and checks strictPermissions on Unix", async () => {
  if (process.platform === "win32") return;
  const dir = mkdtempSync(join(tmpdir(), "mxr-client-symlink-"));
  try {
    const realFile = join(dir, "real-token");
    writeFileSync(realFile, "secret\n", { mode: 0o600 });
    symlinkSync(realFile, join(dir, "bridge-token"));

    assert.equal(await readBridgeToken(dir), undefined);

    const looseDir = mkdtempSync(join(tmpdir(), "mxr-client-perm-"));
    try {
      const tokenPath = join(looseDir, "bridge-token");
      writeFileSync(tokenPath, "loose-secret\n");
      chmodSync(tokenPath, 0o644);
      assert.equal(await readBridgeToken(looseDir), "loose-secret");
      assert.equal(await readBridgeToken(looseDir, { strictPermissions: true }), undefined);
      chmodSync(tokenPath, 0o600);
      assert.equal(await readBridgeToken(looseDir, { strictPermissions: true }), "loose-secret");
    } finally {
      rmSync(looseDir, { recursive: true, force: true });
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("defaultBridgeConfigDirs matches platform rules (ignores relative XDG and empty APPDATA)", () => {
  const mac = defaultBridgeConfigDirs({
    platform: "darwin",
    homeDir: "/Users/test",
    instance: "mxr",
    env: {},
  });
  assert.deepEqual(mac, ["/Users/test/Library/Application Support/mxr", "/Users/test/.config/mxr"]);

  const linuxAbs = defaultBridgeConfigDirs({
    platform: "linux",
    homeDir: "/home/test",
    instance: "mxr-dev",
    env: { XDG_CONFIG_HOME: "/xdg" },
  });
  assert.deepEqual(linuxAbs, ["/xdg/mxr-dev", "/home/test/.config/mxr-dev"]);

  const linuxRel = defaultBridgeConfigDirs({
    platform: "linux",
    homeDir: "/home/test",
    instance: "mxr-dev",
    env: { XDG_CONFIG_HOME: "relative/path" },
  });
  assert.deepEqual(linuxRel, ["/home/test/.config/mxr-dev"]);

  const winEmpty = defaultBridgeConfigDirs({
    platform: "win32",
    homeDir: "C:\\Users\\test",
    instance: "mxr",
    env: { APPDATA: "   " },
  });
  assert.ok(winEmpty[0].includes("AppData"));
  assert.ok(winEmpty[0].includes("Roaming"));
});

test("a chosen profile without a port never falls back to the default daemon", async () => {
  const dir = mkdtempSync(join(tmpdir(), "mxr-client-noport-"));
  try {
    const missing = { code: "bridge_port_not_found" };
    await assert.rejects(createLocalMxrClient({ configDir: dir, env: {} }), missing);
    await assert.rejects(createLocalMxrClient({ env: { MXR_CONFIG_DIR: dir } }), missing);
    writeFileSync(join(dir, "bridge-port"), "65536");
    await assert.rejects(createLocalMxrClient({ configDir: dir, env: {} }), missing);

    for (const chosen of [
      { configDir: dir, env: {} },
      { env: { MXR_CONFIG_DIR: dir } },
      { bridgePortPath: join(dir, "bridge-port"), env: {} },
      { instance: "work", env: {}, homeDir: dir },
      { env: { MXR_INSTANCE: "work" }, homeDir: dir },
    ]) {
      assert.throws(() => resolveLocalBridgeUrlSync(chosen), missing);
      await assert.rejects(discoverLocalBridge(chosen), missing);
    }

    const unchosen = await discoverLocalBridge({ env: {}, homeDir: dir });
    assert.equal(unchosen.port, 42829);
    assert.equal(
      resolveLocalBridgeUrlSync({ env: {}, homeDir: dir }),
      "http://127.0.0.1:42829",
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("timeoutMs bounds a token handshake that never answers", async () => {
  const dir = mkdtempSync(join(tmpdir(), "mxr-client-handshake-"));
  const server = createServer((req, res) => {
    if (req.url === "/api/v1/auth/local-token") return;
    res.writeHead(401, { "content-type": "application/json" });
    res.end(JSON.stringify({ error: "unauthorized" }));
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  try {
    writeFileSync(join(dir, "bridge-port"), String(server.address().port));
    const client = await createLocalMxrClient({ configDir: dir, env: {}, timeoutMs: 100 });
    await assert.rejects(client.get("/api/v1/admin/status", { signal: AbortSignal.timeout(5_000) }), {
      name: "BridgeUnauthorizedError",
    });
  } finally {
    server.closeAllConnections?.();
    await new Promise((resolve) => server.close(resolve));
    rmSync(dir, { recursive: true, force: true });
  }
});

test("a location set in code wins over MXR_* variables", async () => {
  const dir = mkdtempSync(join(tmpdir(), "mxr-client-chosen-"));
  try {
    writeFileSync(join(dir, "bridge-port"), "43123");
    writeFileSync(join(dir, "bridge-token"), "chosen-token");
    writeFileSync(join(dir, "other-port"), "43999");
    writeFileSync(join(dir, "other-token"), "other-token");
    const env = {
      MXR_BRIDGE_URL: "http://127.0.0.1:43998",
      MXR_BRIDGE_PORT_PATH: join(dir, "other-port"),
      MXR_BRIDGE_TOKEN_PATH: join(dir, "other-token"),
    };
    const chosen = await discoverLocalBridge({ configDir: dir, env });
    assert.equal(chosen.port, 43123);
    assert.equal(chosen.token, "chosen-token");
    assert.equal(resolveLocalBridgeUrlSync({ configDir: dir, env }), "http://127.0.0.1:43123");

    const bridgePortPath = join(dir, "bridge-port");
    assert.equal(resolveLocalBridgeUrlSync({ bridgePortPath, env }), "http://127.0.0.1:43123");
    assert.equal(resolveLocalBridgeUrlSync({ env }), "http://127.0.0.1:43998");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
