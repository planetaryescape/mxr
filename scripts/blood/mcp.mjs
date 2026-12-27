import { spawn } from "node:child_process";
import { once } from "node:events";
import { createInterface } from "node:readline";

export async function mcp(d, bin = process.env.MXR_BIN) {
  const processHandle = spawn(bin, ["mcp", "serve"], {
    stdio: ["pipe", "pipe", "pipe"],
    env: { ...process.env, MXR_DAEMON_ADDR: "unix://" + d.socketPath,
      MXR_SOCKET_PATH: d.socketPath, MXR_CONFIG_DIR: d.configDir, MXR_DATA_DIR: d.dataDir,
      MXR_INSTANCE: d.instance, MXR_DAEMON_AUTOSTART: "off" },
  });
  let logs = "";
  processHandle.stderr.on("data", chunk => { logs = (logs + chunk).slice(-2048); });
  const lines = createInterface({ input: processHandle.stdout })[Symbol.asyncIterator]();
  let index = 0;
  function send(method, params, id) {
    processHandle.stdin.write(JSON.stringify({ jsonrpc: "2.0", method, params, id }) + "\n");
  }
  async function request(method, params = {}) {
    const id = ++index;
    send(method, params, id);
    const timer = setTimeout(() => processHandle.kill("SIGKILL"), 30000);
    try {
      for (;;) {
        const row = await lines.next();
        if (row.done) throw new Error("MCP server closed during " + method + " " + logs);
        const reply = JSON.parse(row.value);
        if (reply.id === id) return reply;
        if (reply.id != null) throw new Error("Wrong JSON-RPC id");
      }
    } finally {
      clearTimeout(timer);
    }
  }
  async function stop() {
    if (processHandle.exitCode != null || processHandle.signalCode) return;
    const ended = once(processHandle, "exit");
    processHandle.stdin.end();
    const timer = setTimeout(() => processHandle.kill("SIGKILL"), 5000);
    try {
      const [code] = await ended;
      if (code !== 0) throw new Error("MCP server exited unsuccessfully. " + logs);
    } finally {
      clearTimeout(timer);
    }
  }
  try {
    const init = await request("initialize", {
      protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "test", version: "1" },
    });
    send("notifications/initialized", {});
    const call = async (name, args = {}) => {
      const reply = await request("tools/call", { name: "mxr_" + name, arguments: args });
      return reply.result ?? reply.error;
    };
    return { init: init.result, request, call, stop };
  } catch (error) {
    await stop();
    throw error;
  }
}

export async function profileFixture(profile, messageCount = 12) {
  const { fixture } = await import("./daemon.mjs");
  const { mkdtemp, rm, writeFile } = await import("node:fs/promises");
  const { tmpdir } = await import("node:os");
  const { join } = await import("node:path");
  const root = await mkdtemp(join(tmpdir(), "mxr-profile-"));
  try {
    const path = join(root, "daemon");
    const wrapper = [
      "#!/bin/sh", "set -eu", 'case "$MXR_INSTANCE" in mxr-sdk-conf-*) ;; *) exit 1 ;; esac',
      'cat "$0.toml" >> "$MXR_CONFIG_DIR/config.toml"', 'exec "$MXR_BIN" "$@"', "",
    ];
    await writeFile(path + ".toml", "\n" + profile + "\n", { mode: 0o600 });
    await writeFile(path, wrapper.join("\n"), { mode: 0o700 });
    return await fixture(messageCount, undefined, path);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
}
