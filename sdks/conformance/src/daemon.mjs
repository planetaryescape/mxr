import { spawn } from "node:child_process";
import { existsSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { createServer as createTcpServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

async function findFreePort() {
  return await new Promise((resolvePort, reject) => {
    const server = createTcpServer();
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const addr = server.address();
      const port = typeof addr === "object" && addr ? addr.port : 0;
      server.close(() => resolvePort(port));
    });
  });
}

async function waitForBridgeHealth(bridgeUrl, timeoutMs = 20_000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const res = await fetch(`${bridgeUrl}/api/v1/health`, {
        signal: AbortSignal.timeout(1_000),
      });
      if (res.ok) {
        return await res.json();
      }
    } catch {
      await new Promise((r) => setTimeout(r, 100));
    }
  }
  throw new Error(`mxr bridge at ${bridgeUrl} did not become healthy within ${timeoutMs}ms`);
}

function startupCut() {
  const at = new Date(Date.now() - 60_000);
  return `${String(at.getHours()).padStart(2, "0")}:${String(at.getMinutes()).padStart(2, "0")}`;
}

export function resolveMxrBinary(repoRoot) {
  const candidates = [
    process.env.MXR_BIN,
    join(repoRoot, "target-cli/debug/mxr"),
    join(repoRoot, "target/debug/mxr"),
    join(repoRoot, "target-cli/release/mxr"),
    join(repoRoot, "target/release/mxr"),
  ].filter(Boolean);
  for (const candidate of candidates) {
    const full = resolve(candidate);
    if (existsSync(full)) return full;
  }
  throw new Error(
    `Could not find mxr binary (checked MXR_BIN and target-cli/debug/mxr). Build it with: cargo build -p mxr`,
  );
}

export async function startTestDaemon(repoRoot, options = {}) {
  const bin = options.bin ?? resolveMxrBinary(repoRoot);
  const rootDir = join(
    tmpdir(),
    `mxr-sdk-conf-${process.pid}-${Date.now()}-${Math.random().toString(16).slice(2, 8)}`,
  );
  const configDir = join(rootDir, "config");
  const dataDir = join(rootDir, "data");
  const runDir = join(rootDir, "run");
  const spoolDir = join(rootDir, "spool");
  const socketPath = join(runDir, "mxr.sock");
  const token = options.token ?? `conf-token-${Math.random().toString(16).slice(2)}`;
  const bridgePort = await findFreePort();
  const bridgeUrl = `http://127.0.0.1:${bridgePort}`;

  mkdirSync(configDir, { recursive: true });
  mkdirSync(dataDir, { recursive: true });
  mkdirSync(runDir, { recursive: true });
  mkdirSync(spoolDir, { recursive: true });

  const tokenPath = join(configDir, "bridge-token");
  writeFileSync(tokenPath, `${token}\n`, { mode: 0o600 });
  writeFileSync(join(configDir, "bridge-port"), `${bridgePort}\n`, { mode: 0o600 });
  writeFileSync(
    join(configDir, "config.toml"),
    `[general]
default_account = "fake"

[llm]
enabled = false

[search.semantic]
enabled = false
auto_download_models = false

[records]
pdf_prefetch = false

[bridge]
enabled = true
bind = "127.0.0.1"
port = ${bridgePort}
token_path = ${JSON.stringify(tokenPath)}

[updates]
cuts = [${JSON.stringify(startupCut())}]

[accounts.fake]
name = "Conformance Fake"
email = "alex@demo.mxr.local"

[accounts.fake.sync]
type = "fake"

[accounts.fake.send]
type = "fake"
`,
  );

  const logs = [];
  const instance = `mxr-sdk-conf-${process.pid}-${bridgePort}`;
  const env = {
    ...process.env,
    MXR_INSTANCE: instance,
    MXR_CONFIG_DIR: configDir,
    MXR_DATA_DIR: dataDir,
    MXR_SOCKET_PATH: socketPath,
    MXR_FAKE_DATASET: "demo",
    MXR_FAKE_MESSAGE_COUNT: String(options.messageCount ?? 120),
    MXR_FAKE_SPOOL_DIR: spoolDir,
    MXR_DAEMON_AUTOSTART: "off",
  };

  const child = spawn(bin, ["daemon", "--foreground", "--bridge-port", String(bridgePort)], {
    cwd: repoRoot,
    env,
    stdio: ["ignore", "pipe", "pipe"],
  });

  const keepLog = (chunk) => {
    for (const line of chunk.toString("utf8").split("\n")) {
      if (!line) continue;
      logs.push(line);
      if (logs.length > 100) logs.shift();
    }
  };
  child.stdout?.on("data", keepLog);
  child.stderr?.on("data", keepLog);

  let exited = false;
  let exitInfo = null;
  child.on("exit", (code, signal) => {
    exited = true;
    exitInfo = { code, signal };
  });

  const stop = async () => {
    if (!exited && child.pid) {
      child.kill("SIGTERM");
      await new Promise((res) => {
        const timer = setTimeout(() => {
          if (!exited) child.kill("SIGKILL");
          res();
        }, 3_000);
        child.once("exit", () => {
          clearTimeout(timer);
          res();
        });
      });
    }
    rmSync(rootDir, { recursive: true, force: true });
  };

  try {
    const health = await waitForBridgeHealth(bridgeUrl, 25_000);
    if (exited) {
      throw new Error(`mxr daemon exited early (${JSON.stringify(exitInfo)}): ${logs.join("\n")}`);
    }

    const syncRes = await fetch(`${bridgeUrl}/api/v1/mail/sync/all`, {
      method: "POST",
      headers: {
        authorization: `Bearer ${token}`,
        "content-type": "application/json",
      },
      body: "{}",
      signal: AbortSignal.timeout(20_000),
    });
    if (!syncRes.ok) {
      throw new Error(`initial sync failed (${syncRes.status}): ${await syncRes.text()}`);
    }

    const wsRes = await fetch(`${bridgeUrl}/api/v1/mail/archive-operations/workspace`, {
      headers: { authorization: `Bearer ${token}` },
      signal: AbortSignal.timeout(5_000),
    });
    if (!wsRes.ok) {
      throw new Error(`workspace lookup failed (${wsRes.status}): ${await wsRes.text()}`);
    }
    const wsJson = await wsRes.json();
    const workspace = wsJson.workspace;

    return {
      rootDir,
      configDir,
      dataDir,
      socketPath,
      bridgePort,
      bridgeUrl,
      token,
      instance,
      health,
      workspace,
      logs,
      stop,
    };
  } catch (error) {
    await stop();
    throw new Error(`${error instanceof Error ? error.message : String(error)}\nDaemon logs:\n${logs.join("\n")}`);
  }
}
