import { once } from "node:events";
import { createConnection } from "node:net";
import { setTimeout as delay } from "node:timers/promises";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { startTestDaemon } from "../../sdks/conformance/src/daemon.mjs";

const run = promisify(execFile);

export async function connect(socketPath, source = "script") {
  const socket = createConnection(socketPath);
  await once(socket, "connect");
  const input = socket[Symbol.asyncIterator]();
  let buffer = Buffer.alloc(0);
  let nextId = 0;
  const events = [];
  const close = () => socket.destroy();

  async function receive(timeout = 10000) {
    const timer = setTimeout(() => socket.destroy(new Error("IPC response timed out")), timeout);
    try {
      while (buffer.length < 4 || buffer.length < 4 + buffer.readUInt32BE()) {
        const chunk = await input.next();
        if (chunk.done) throw new Error("Daemon closed the connection");
        buffer = Buffer.concat([buffer, chunk.value]);
        if (buffer.length >= 4 && buffer.readUInt32BE() > 16 * 1024 * 1024) throw new Error("Oversized IPC frame");
      }
      const end = 4 + buffer.readUInt32BE();
      const message = JSON.parse(buffer.toString("utf8", 4, end));
      buffer = buffer.subarray(end);
      return message;
    } finally {
      clearTimeout(timer);
    }
  }

  async function request(cmd, fields = {}, expected_workspace, timeout) {
    const id = ++nextId;
    const body = Buffer.from(JSON.stringify({ id, source, expected_workspace, payload: { type: "Request", cmd, ...fields } }));
    const header = Buffer.alloc(4);
    header.writeUInt32BE(body.length);
    socket.write(Buffer.concat([header, body]));
    for (;;) {
      const reply = await receive(timeout);
      if (reply.payload.type === "Event") {
        events.push(reply.payload);
        continue;
      }
      if (reply.payload.type !== "Response" || reply.id !== id) throw new Error("Unexpected IPC response");
      if (reply.payload.status !== "Ok") {
        throw Object.assign(new Error(reply.payload.message), { code: reply.payload.code });
      }
      return reply.payload.data;
    }
  }

  try {
    await request("DeclareClient", { kind: source, protocol_version: 41 });
    return { request, receive, events, close };
  } catch (error) {
    close();
    throw error;
  }
}

export async function fixture(messageCount = 12, fakeNow, bin) {
  if (!process.env.MXR_BIN) throw new Error("Set MXR_BIN to the daemon binary under test");
  const previousSecrets = process.env.MXR_SECRETS_PATH;
  const previousNow = process.env.MXR_FAKE_NOW;
  if (fakeNow) process.env.MXR_FAKE_NOW = fakeNow.toISOString().replace(/\.\d+Z$/, "Z");
  delete process.env.MXR_SECRETS_PATH;
  const daemon = await startTestDaemon(process.cwd(), { messageCount, bin }).finally(() => {
    if (previousNow === undefined) delete process.env.MXR_FAKE_NOW;
    else process.env.MXR_FAKE_NOW = previousNow;
    if (previousSecrets !== undefined) process.env.MXR_SECRETS_PATH = previousSecrets;
  });
  try {
    const client = await connect(daemon.socketPath);
    const stop = async () => {
      client.close();
      await daemon.stop();
    };
    const http = (path, init = {}) => fetch(daemon.bridgeUrl + "/api/v1" + path, {
      ...init,
      headers: { authorization: "Bearer " + daemon.token, ...init.headers },
      signal: init.signal ?? AbortSignal.timeout(15000),
    });
    const command = (...args) => run(process.env.MXR_BIN, args, {
        timeout: 20000,
        maxBuffer: 16 * 1024 * 1024,
        env: {
          ...process.env,
          MXR_SECRETS_PATH: daemon.configDir + "/secrets.toml",
          MXR_DAEMON_ADDR: "unix://" + daemon.socketPath,
          MXR_SOCKET_PATH: daemon.socketPath,
          MXR_CONFIG_DIR: daemon.configDir,
          MXR_DATA_DIR: daemon.dataDir,
          MXR_INSTANCE: daemon.instance,
          MXR_DAEMON_AUTOSTART: "off",
        },
      });
    const text = async (...args) => (await command(...args)).stdout;
    const cli = async (...args) => {
      const stdout = await text(...args, "--format", "json");
      return stdout ? JSON.parse(stdout) : null;
    };
    const searchEnvelopes = async (query, ...args) => {
      const { results } = await cli("search", query, ...args);
      const message_ids = results.map(item => item.message_id);
      if (!message_ids.length) return [];
      return (await client.request("ListEnvelopesByIds", { message_ids })).envelopes;
    };
    const until = Date.now() + 90000;
    for (;;) {
      const status = await client.request("GetStatus");
      if (status.sync_statuses?.length && status.sync_statuses.every(a => a.last_success_at && !a.sync_in_progress)) {
        const request = (cmd, fields, owner = daemon.workspace, timeout) => client.request(cmd, fields, owner, timeout);
        return { ...daemon, ...client, request, cli, text, command, searchEnvelopes, http, stop, status };
      }
      if (Date.now() >= until) throw new Error("Timed out waiting for initial mailbox sync");
      await delay(50);
    }
  } catch (error) {
    await daemon.stop();
    throw error;
  }
}
