import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { fixture } from "./daemon.mjs";

test("the CLI, bridge and IPC share chime preferences and reject a bad volume atomically", async t => {
  const d = await fixture();
  t.after(d.stop);
  const path = "/platform/notifications/chimes";
  const defaults = (await d.request("GetNotificationChimes")).config;
  assert.equal(defaults.volume, 0.35);
  assert.equal(defaults.enabled, false);
  assert.deepEqual(await d.cli("chimes"), defaults);
  assert.deepEqual(await (await d.http(path)).json(), { kind: "NotificationChimes", config: { ...defaults, volume: Math.fround(defaults.volume) } });
  const response = await d.http(path, {
    method: "POST", headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ archived: "glass", volume: 0.5 }),
  });
  const config = { ...defaults, archived: "glass", volume: 0.5 };
  assert.equal(response.status, 200);
  assert.deepEqual((await response.json()).config, config);
  await assert.rejects(d.request("PatchNotificationChimes", { patch: { new_mail: "pop", volume: -1 } }), /volume/);
  assert.deepEqual(await d.cli("chimes"), config);
  const quiet = { ...config, new_mail: "none" };
  assert.deepEqual(JSON.parse(await d.text("chimes", "--format", "json", "set", "new-mail", "none")), quiet);
  assert.deepEqual(JSON.parse(await d.text("chimes", "--format", "json", "test", "new-mail")),
    { event: "new_mail", sound: "none", played: false });
  assert.match(await readFile(join(d.configDir, "config.toml"), "utf8"), /new_mail\s*=\s*"none"/);
  assert.deepEqual((await d.request("UpdateNotificationChimes", { config: defaults })).config, defaults);
});

test("the daemon lists apps for the host and tracks a single local install through retry", async t => {
  const root = await mkdtemp(join(tmpdir(), "mxr-companion-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  await mkdir(join(root, "Raycast.app"));
  const ext = join(root, ".config/raycast/extensions/local");
  await mkdir(ext, { recursive: true });
  await writeFile(join(ext, "package.json"), JSON.stringify({ name: "mxr", author: "other" }));
  const download = join(root, "curl");
  await writeFile(download, '#!/bin/bash\nprintf "%s\\n" "$*" >> "$HOME/log"\nexit 1\n', { mode: 0o700 });
  const env = process.env;
  process.env = { ...env, HOME: root, EMAIL_TODOS_APP_DIR: root, EMAIL_TODOS_INSTALL_DIR: root,
    PATH: root, HTTPS_PROXY: "http://127.0.0.1:1", NO_PROXY: "localhost,127.0.0.1" };
  let d;
  try {
    d = await fixture();
  } finally {
    process.env = env;
  }
  t.after(d.stop);
  const listing = await d.request("ListCompanionApps");
  assert.deepEqual(await d.cli("apps"), listing.apps);
  if (process.platform === "darwin") {
    const raycast = listing.apps.find(app => app.id === "raycast");
    assert.equal(raycast.state, "not_installed");
    await assert.rejects(d.request("InstallCompanionApp", { app: "raycast" }), /own store/);
    await writeFile(join(ext, "package.json"), JSON.stringify({ name: "mxr", author: "bhekanik" }));
    assert.equal((await d.cli("apps")).find(app => app.id === "raycast").state, "installed");
  }
  const state = value => value.apps.find(app => app.id === "email_todos");
  if (state(listing)?.state !== "not_installed") return;
  const install = () => d.request("InstallCompanionApp", { app: "email_todos" });
  async function waitFor(target) {
    for (let i = 0; i < 120; i++) {
      const app = state(await d.request("ListCompanionApps"));
      if (app.state === target) return app;
      if (app.state !== "installing") assert.fail(JSON.stringify(app));
      await delay(50);
    }
    assert.fail("Timed out waiting for " + target);
  }
  assert.equal(state(await install()).state, "installing");
  assert.match((await waitFor("failed")).problem, /download/);
  await writeFile(download, '#!/bin/bash\nprintf "%s\\n" "$*" >> "$HOME/log"\n/bin/sleep 0.25\nprintf "%s\\n" \'/bin/mkdir -p "$HOME/Email To-Dos.app"\' \'echo done > "$HOME/email-todos"\'\n');
  assert.equal(state(await install()).state, "installing");
  assert.equal(state(await install()).state, "installing");
  await waitFor("installed");
  assert.equal(state(await install()).state, "installed");
  const calls = (await readFile(join(root, "log"), "utf8")).trim().split("\n");
  assert.equal(calls.length, 2);
  assert.match(calls[1], /planetaryescape\/mxr\/v[\d.]+\/clients\/blood-todos\/install.sh/);
});
