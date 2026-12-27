import assert from "node:assert/strict";
import { test } from "node:test";
import { fixture } from "./daemon.mjs";

test("saved searches share the live query and account scope, and keep their identity on rename", async t => {
  const d = await fixture();
  t.after(d.stop);
  const name = "Team";
  const { search } = await d.cli("saved", "add", name, "is:inbox");
  const rows = await d.cli("saved", "run", name);
  assert.equal(rows.length, 4);
  await assert.rejects(d.cli("saved", "add", name, "is:read"));
  const { counts } = await d.request("ListSavedSearchUnreadCounts");
  assert.equal(counts[search.id], 1);
  await d.request("UpdateSavedSearch", { name, new_name: "Updates", query: "is:inbox is:unread", position: -1 });
  assert.deepEqual((await d.cli("saved", "list")).map(x => x.id), [search.id]);
  assert.equal((await d.cli("saved", "run", "Updates")).length, 1);
  await d.cli("saved", "delete", "Updates", "--dry-run");
  assert.equal((await d.cli("saved", "list")).length, 1);
  await d.cli("saved", "delete", "Updates");
  assert.deepEqual(await d.cli("saved", "list"), []);
});

test("signature defaults resolve from address to account to global and reflect edits", async t => {
  const d = await fixture();
  t.after(d.stop);
  const [account] = await d.cli("accounts");
  const id = account.id ?? account.account_id;
  assert.ok(id);
  await d.cli("snippets", "set", "hi", "Hello {name}", "--vars", "name");
  assert.deepEqual((await d.cli("snippets"))[0].vars, ["name"]);
  await d.cli("snippets", "remove", "hi");
  assert.deepEqual(await d.cli("snippets"), []);
  const from = "sender@example.test";
  await d.cli("accounts", "addresses", "add", from);
  for (const [key, scope] of [["global", []], ["local", ["--account", id]], ["exact", ["--account", id, "--from", from]]]) {
    await d.cli("signatures", "set", key, key);
    await d.cli("signatures", "default", key, ...scope);
  }
  assert.equal((await d.cli("signatures", "defaults")).length, 6);
  const body = async (...args) => (await d.cli("compose", "--to", "reader@example.test", "--subject", "News", "--body", "Hello", "--from", from, "--dry-run", ...args)).draft.body_markdown;
  assert.equal(await body(), "Hello\n-- \nexact");
  assert.equal(await body("--no-signature"), "Hello");
  await d.cli("signatures", "set", "exact", "Thanks");
  assert.equal(await body(), "Hello\n-- \nThanks");
  await d.cli("signatures", "remove", "exact");
  assert.equal(await body(), "Hello\n-- \nlocal");
  await d.cli("signatures", "clear-default", "--kind", "new", "--account", id);
  assert.equal(await body(), "Hello\n-- \nglobal");
});

test("sender ownership changes only on confirmed address updates", async t => {
  const d = await fixture();
  t.after(d.stop);
  const email = "second@example.test";
  const edit = (...args) => d.cli("accounts", "addresses", ...args);
  const resolve = () => d.request("ResolveSendFrom", { from: { email } });
  await edit("add", email, "--dry-run");
  await assert.rejects(resolve());
  await edit("add", email);
  assert.equal((await resolve()).from.email, email);
  const original = (await edit("list"))[0].email;
  await edit("set-primary", email);
  assert.equal((await d.request("ResolveSendFrom")).from.email, email);
  await assert.rejects(edit("remove", email, "--dry-run"));
  await edit("set-primary", original);
  await edit("remove", email);
  await assert.rejects(resolve());
});
