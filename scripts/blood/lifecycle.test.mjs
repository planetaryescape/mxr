import assert from "node:assert/strict";
import { test } from "node:test";
import { mkdtemp, mkdir, writeFile, readFile, rm } from "node:fs/promises";
import { execFile, spawn } from "node:child_process";
import { once } from "node:events";
import { join, resolve } from "node:path";
import { promisify } from "node:util";

const execute = promisify(execFile);
const bin = process.env.MXR_BIN;

async function isolated(t) {
  if (!bin) throw new Error("Set MXR_BIN to the daemon binary under test");
  const dir = resolve("target-cli/blood-tests");
  await mkdir(dir, { recursive: true });
  const cwd = await mkdtemp(join(dir, "run-"));
  const env = {
    PATH: process.env.PATH, HOME: cwd, MXR_INSTANCE: "local-test",
    MXR_CONFIG_DIR: cwd, MXR_DATA_DIR: cwd, MXR_SOCKET_PATH: "profile.sock",
    MXR_SYNC_INTERVAL: "1200",
  };
  const file = join(cwd, "config.toml");
  await writeFile(file, "[general]\nsync_interval=40\n[accounts.test]\nname='Test'\nemail='mail@example.test'\n[accounts.test.sync]\ntype='fake'\n");
  const opts = { env, cwd, timeout: 15000 };
  const run = async (...args) => (await execute(bin, args, opts)).stdout.trim();
  const json = async (...args) => JSON.parse(await run(...args, "--format", "json"));
  t.after(async () => {
    await run("daemon", "stop", "--confirm");
    await rm(cwd, { recursive: true });
  });
  return { run, json, file, opts };
}

function frame(id, cmd, extra = {}) {
  const payload = { type: "Request", cmd, ...extra };
  const json = Buffer.from(JSON.stringify({ id, source: "script", payload }));
  const length = Buffer.alloc(4);
  length.writeUInt32BE(json.length);
  return Buffer.concat([length, json]);
}

async function pingStdio(opts, ...args) {
  const child = spawn(bin, ["daemon", ...args], { ...opts, stdio: "pipe" });
  const stdout = [], stderr = [];
  child.stdout.on("data", b => stdout.push(b));
  child.stderr.on("data", b => stderr.push(b));
  child.stdin.end(Buffer.concat([frame(1, "DeclareClient", { protocol_version: 41, kind: "script" }), frame(2, "Ping")]));
  const [exit, signal] = await once(child, "close");
  assert.equal(exit, 0, signal || Buffer.concat(stderr).toString());
  const bytes = Buffer.concat(stdout);
  const kinds = [];
  for (let i = 0; i < bytes.length;) {
    const n = bytes.readUInt32BE(i);
    i += 4;
    const message = JSON.parse(bytes.toString("utf8", i, i + n));
    i += n;
    if (message.payload.type === "Response") kinds.push(message.payload.data.kind);
  }
  assert.deepEqual(kinds, ["Ack", "Pong"]);
}

test("config changes start from disk and environment overrides stay out of the file", async t => {
  const { run, json, file } = await isolated(t);
  assert.equal(await run("config", "path"), file);
  assert.equal(await json("config", "get", "general.sync_interval"), 1200);
  assert.equal((await json("config", "show")).snooze.morning_hour, 9);
  const before = await readFile(file, "utf8");
  assert.equal((await json("config", "set", "todo.enabled", "no", "--dry-run")).dry_run, true);
  assert.equal(await readFile(file, "utf8"), before);
  await run("config", "set", "todos.enabled", "no");
  assert.equal(await json("config", "get", "todo.enabled"), false);
  assert.match(await readFile(file, "utf8"), /sync_interval=40/);
  await assert.rejects(run("config", "set", "snooze.morning_hour", "72"), /hour/);
  assert.equal(await json("config", "get", "snooze.morning_hour"), 9);
});

test("stdio can own an isolated daemon or relay to a running socket", async t => {
  const { run, json, opts } = await isolated(t);
  await pingStdio(opts, "--stdio");
  const first = await json("status");
  assert.ok(first.daemon_pid > 0);
  assert.ok(first.total_messages > 0);
  await pingStdio(opts, "dial-stdio");
  await assert.rejects(run("daemon", "--stdio"), /lock/);
  assert.match(await run("daemon", "stop", "--dry-run"), /Would stop/);
  assert.equal((await json("status")).daemon_pid, first.daemon_pid);
  let last = first;
  for (let n = 0; n < 4; ++n) {
    await run("restart");
    const next = await json("status");
    assert.notEqual(next.daemon_pid, last.daemon_pid);
    assert.equal(next.total_messages, first.total_messages);
    last = next;
  }
  await run("daemon", "stop", "--confirm");
  assert.match(await run("daemon", "stop", "--dry-run"), /is stopped/);
});

test("setup and sticky demo profiles remain separate across CLI runs", async t => {
  const { run, json, opts, file } = await isolated(t);
  const preview = await json("setup", "--demo", "--dry-run");
  assert.equal(preview.dry_run, true);
  assert.doesNotMatch(await readFile(file, "utf8"), /demo@example/);
  await run("setup", "--demo");
  await assert.rejects(run("setup", "--demo"), /already exists/);
  const before = await readFile(file, "utf8");
  delete opts.env.MXR_SOCKET_PATH;
  opts.env.MXR_CONFIG_DIR = ".";
  opts.env.MXR_DATA_DIR = ".";
  opts.env.XDG_RUNTIME_DIR = ".";
  try {
    assert.equal((await json("demo", "status")).active, false);
    assert.equal((await json("demo", "--messages", "42", "--no-tui")).active, true);
    assert.equal((await json("status")).total_messages, 42);
    const accounts = await json("accounts");
    assert.deepEqual(accounts.map(a => a.key).sort(), ["personal", "work"]);
    const sample = await json("draft", "--to", "reader@example.test", "--purpose", "Confirm the date.");
    assert.equal(sample.model, "mxr-demo-canned");
    assert.equal(sample.provenance.locality, "local");
    assert.equal((await json("demo", "status")).messages, 42);
    assert.equal((await json("demo", "reset", "--dry-run")).active, true);
    await run("demo", "stop");
    assert.equal((await json("demo", "status")).active, false);
    assert.equal(await readFile(file, "utf8"), before);
    assert.deepEqual((await json("accounts")).map(a => a.key).sort(), ["demo", "test"]);
  } finally {
    await run("demo", "stop");
  }
});
