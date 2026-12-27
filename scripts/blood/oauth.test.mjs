import assert from "node:assert/strict";
import { test } from "node:test";
import { createHash } from "node:crypto";
import { readFile, readdir, stat } from "node:fs/promises";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { connect } from "./daemon.mjs";
import { gmailAccount, testProvider } from "./oauth.mjs";

const token = { access_token: "private-access-token", refresh_token: "private-refresh-token", expires_in: 3600 };

test("a client-owned callback exchanges one matching code, checks PKCE and saves only on request", async t => {
  const d = await testProvider(t, r => r.url.pathname === "/token" ? [200, token] : [404, {}]);
  const s = await d.start();
  assert.equal(s.state, "waiting_for_user");
  const query = new URL(s.auth_url).searchParams;
  assert.equal(query.get("client_id"), "test-client");
  assert.equal(query.get("redirect_uri"), "http://127.0.0.1:53111");
  assert.equal(query.get("code_challenge_method"), "S256");
  assert.equal(query.get("state").length, 64);
  assert.doesNotMatch(s.auth_url, /local-client-secret/);
  await assert.rejects(connect(d.socketPath, "agent"), /agents\.profiles\.agent/);
  const other = await connect(d.socketPath, "web");
  t.after(other.close);
  await assert.rejects(other.request("GetAuthSession", { session_id: s.session_id }), /another device/);
  assert.equal((await d.finish(s)).state, "authorized");
  assert.equal(d.requests.length, 1);
  const sent = d.requests[0].form;
  assert.equal(sent.get("grant_type"), "authorization_code");
  assert.equal(sent.get("code"), "sample-code");
  assert.equal(sent.get("client_secret"), "local-client-secret");
  assert.equal(createHash("sha256").update(sent.get("code_verifier")).digest("base64url"), query.get("code_challenge"));
  assert.equal((await d.cli("accounts")).length, 1);
  await assert.rejects(d.finish(s), /already used/);
  assert.equal(d.requests.length, 1);
  const saved = await d.request("CompleteAuthSession", { session_id: s.session_id, save_account: true });
  assert.equal(saved.session.state, "authorized", saved.session.error);
  const accounts = (await d.request("ListAccountsConfig")).accounts;
  assert.equal(accounts.length, 2);
  assert.doesNotMatch(JSON.stringify(accounts), /private-|local-client-secret/);
  assert.doesNotMatch(await readFile(join(d.configDir, "config.toml"), "utf8"), /private-|local-client-secret/);
  const dir = join(d.dataDir, "tokens");
  const files = await readdir(dir);
  assert.equal(files.length, 1);
  assert.equal((await stat(join(dir, files[0]))).mode & 0o777, 0o600);
  assert.equal((await d.start(gmailAccount(), { reauthorize: false })).state, "authorized");
});

test("mismatched or cancelled callbacks cannot reach the provider", async t => {
  const d = await testProvider(t, () => [200, token]);
  const s = await d.start();
  await assert.rejects(d.finish(s, false, { code: "sample", state: "wrong" }), /does not match/);
  assert.equal((await d.request("GetAuthSession", { session_id: s.session_id })).session.state, "failed");
  const other = await d.start();
  assert.equal((await d.request("CancelAuthSession", { session_id: other.session_id })).session.state, "cancelled");
  await assert.rejects(d.finish(other), /no longer pending/);
  assert.equal(d.requests.length, 0);
});

test("the daemon accepts a browser callback on its assigned loopback port and closes the listener", async t => {
  const d = await testProvider(t, () => [200, token]);
  const s = await d.start(gmailAccount(), { redirect_port: null });
  const query = new URL(s.auth_url).searchParams;
  const target = new URL(query.get("redirect_uri"));
  assert.equal(target.hostname, "127.0.0.1");
  target.searchParams.set("state", query.get("state"));
  target.searchParams.set("code", "example");
  const response = await fetch(target, { signal: AbortSignal.timeout(5000) });
  assert.equal(response.status, 200);
  assert.doesNotMatch(await response.text(), /example|private-/);
  assert.equal((await d.request("GetAuthSession", { session_id: s.session_id })).session.state, "authorized");
  await assert.rejects(fetch(target));
});

test("device authorization waits for user approval, then refreshes without another device prompt", async t => {
  let polls = 0;
  const d = await testProvider(t, r => {
    if (r.url.pathname === "/devicecode") return [200, { device_code: "demo", user_code: "LOCAL-USER", verification_uri: "https://example.test/verify", interval: 1, expires_in: 90 }];
    if (r.form.get("grant_type") === "refresh_token") return [200, { access_token: "new-token", expires_in: 3600 }];
    return ++polls === 1 ? [400, { error: "authorization_pending" }] : [200, { ...token, expires_in: 45 }];
  });
  const sync = { type: "outlook_work", client_id: "test-client", token_ref: "mxr/outlook" };
  const account = { ...gmailAccount("work"), sync, send: sync };
  const session = await d.start(account, { flow: "device", redirect_port: null });
  assert.equal(session.user_code, "LOCAL-USER");
  assert.equal(session.flow, "device");
  assert.doesNotMatch(JSON.stringify(session), /device_code/);
  let state;
  for (let i = 0; i < 35 && state !== "authorized"; i++) {
    await delay(100);
    state = (await d.request("GetAuthSession", { session_id: session.session_id })).session.state;
  }
  assert.equal(state, "authorized");
  assert.equal(polls, 2);
  const again = await d.start(account, { redirect_port: null, reauthorize: false });
  assert.equal(again.state, "authorized");
  assert.equal(d.requests.at(-1).form.get("refresh_token"), token.refresh_token);
});
