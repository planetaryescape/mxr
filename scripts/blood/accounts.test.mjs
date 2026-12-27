import assert from "node:assert/strict";
import { test } from "node:test";
import { readFile, stat } from "node:fs/promises";
import { join } from "node:path";
import { fixture } from "./daemon.mjs";

const sendOnly = {
  key: "second",
  name: "Reader Two",
  email: "reader@example.test",
  enabled: true,
  sync: null,
  send: { type: "smtp", host: "localhost", port: 2526, tls_mode: "none", use_tls: false,
    username: "reader", auth_required: true, password_ref: "mxr/test/smtp", password: "local-password" },
  is_default: true,
};

test("account edits reload atomically and never return stored credentials", async t => {
  const d = await fixture();
  t.after(d.stop);
  const path = join(d.configDir, "config.toml");
  const secret = join(d.configDir, "secrets.toml");
  const operation = async (cmd, fields = {}) => (await d.request(cmd, fields)).result;
  const before = await readFile(path, "utf8");
  const preview = await operation("SetAccountIdentity", { key: "fake", color: "green", tag: "r1", dry_run: true });
  assert.equal(preview.ok, true, preview.summary);
  assert.equal(await readFile(path, "utf8"), before);
  const set = await operation("SetAccountIdentity", { key: "fake", color: "green", tag: "r1", dry_run: false });
  assert.equal(set.ok, true, set.summary);
  const add = await operation("UpsertAccountConfig", { account: sendOnly });
  assert.equal(add.ok, true, add.summary);
  assert.equal((await stat(secret)).mode & 0o777, 0o600);
  assert.match(await readFile(secret, "utf8"), /local-password/);
  const after = await readFile(path, "utf8");
  assert.doesNotMatch(after, /local-password/);
  const { accounts } = await d.request("ListAccountsConfig");
  assert.equal(accounts.length, 2);
  assert.doesNotMatch(JSON.stringify(accounts), /local-password/);
  const smtp = accounts.find(a => a.key === "second");
  assert.equal(smtp.is_default, true);
  assert.equal(smtp.sync, null);
  assert.equal(smtp.send.password_ref, sendOnly.send.password_ref);
  assert.equal((await operation("SetAccountIdentity", { key: "second", tag: "R1" })).ok, false);
  assert.equal((await operation("UpsertAccountConfig", { account: { ...sendOnly, send: { ...sendOnly.send, host: "public.example.test", password: "changed" } } })).ok, false);
  assert.equal(await readFile(path, "utf8"), after);
  assert.doesNotMatch(await readFile(secret, "utf8"), /changed/);
  assert.equal((await operation("DisableAccountConfig", { key: "second" })).ok, true);
  const list = await d.cli("accounts");
  assert.equal(list.find(a => a.key === "second").enabled, false);
  const first = list.find(a => a.key === "fake");
  assert.equal(first.is_default, true);
  assert.deepEqual(first.identity, { tag: "R1", color: "green" });
  assert.equal((await operation("SetDefaultAccount", { key: "second" })).ok, false);
});

test("purge preview matches removal and disabling preserves cached mail", async t => {
  const d = await fixture();
  t.after(d.stop);
  const before = (await d.request("GetStatus")).total_messages;
  assert.ok(before > 0);
  const operation = async (cmd, fields) => (await d.request(cmd, fields)).result;
  const config = (await d.request("ListAccountsConfig")).accounts[0];
  const result = await operation("TestAccountConfig", { account: config });
  assert.equal(result.ok, true, result.summary);
  assert.equal(result.sync.ok, true);
  assert.equal(result.send.ok, true);
  assert.equal((await operation("DisableAccountConfig", { key: "fake" })).ok, true);
  assert.equal((await d.request("GetStatus")).total_messages, before);
  const remove = dry_run => operation("RemoveAccountConfig", { key: "fake", purge_local_data: true, dry_run });
  const preview = await remove(true);
  assert.match(preview.summary, new RegExp("purge " + before + " cached"));
  assert.equal((await d.request("GetStatus")).total_messages, before);
  const actual = await remove(false);
  assert.equal(actual.ok, true, actual.summary);
  assert.match(actual.summary, new RegExp("purge " + before + " cached"));
  assert.equal((await d.request("GetStatus")).total_messages, 0);
  assert.deepEqual((await d.request("ListAccountsConfig")).accounts, []);
});

test("account CLI resolves known hosts and refuses unconfirmed removal", async t => {
  const d = await fixture();
  t.after(d.stop);
  assert.deepEqual(await d.cli("accounts", "discover", "reader@gmail.com"), { provider: "gmail", source: "known_domain" });
  const apple = await d.cli("accounts", "discover", "reader@icloud.com");
  assert.equal(apple.imap.username, "reader");
  assert.equal(apple.smtp.username, "reader@icloud.com");
  assert.equal((await d.cli("accounts", "discover", "reader@outlook.co.uk")).provider, "outlook_personal");
  await assert.rejects(d.cli("accounts", "discover", "reader@127.0.0.1"), /full email address/);
  const add = () => d.cli("accounts", "add", "smtp", "--account-name", "outgoing", "--email", "reader@example.test",
    "--smtp-no-auth", "--smtp-host", "localhost", "--smtp-port", "2587");
  assert.equal((await add()).ok, true);
  await assert.rejects(add(), /already exists/);
  const show = await d.cli("accounts", "show", "outgoing");
  assert.equal(show.send.port, 2587);
  assert.equal(show.send.auth_required, false);
  assert.equal((await d.cli("accounts", "identity", "outgoing", "--tag", "b2")).ok, true);
  await assert.rejects(d.cli("accounts", "remove", "outgoing"), /--dry-run/);
  assert.match((await d.cli("accounts", "remove", "outgoing", "--dry-run")).summary, /detach 0 cached/);
  assert.equal((await d.cli("accounts", "remove", "outgoing", "--yes")).ok, true);
  assert.equal((await d.cli("accounts")).length, 1);
});
