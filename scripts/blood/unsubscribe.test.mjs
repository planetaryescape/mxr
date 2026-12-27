import assert from "node:assert/strict";
import { test } from "node:test";
import { join } from "node:path";
import { readdir, writeFile } from "node:fs/promises";
import { fixture } from "./daemon.mjs";

async function delivery(d, name, method = "", sender = "news@unit.test") {
  const list = method ? "List-Unsubscribe: <" + method + ">\n" : "";
  await writeFile(join(d.rootDir, "spool", name + ".msg"), "From: " + sender + "\nSubject: " + name + "\n" + list + "\nExample");
  await d.request("SyncNow", { account_id: d.status.sync_statuses[0].account_id, background: false });
  return (await d.searchEnvelopes("from:" + sender)).find(m => m.subject === name).id;
}

test("a sender purge excludes personal mail and later deliveries, and its receipt prevents duplicate sends", async t => {
  const d = await fixture();
  t.after(d.stop);
  const address = "news@unit.test";
  const direct = await delivery(d, "conversation");
  const method = "mailto:stop@unit.test?subject=unsubscribe";
  const news = await delivery(d, "newsletter", method);
  const preview = await d.cli("unsubscribe", address, "--purge", "--dry-run");
  assert.deepEqual(preview.message_ids, [news]);
  assert.equal(preview.status, "preview");
  const later = await delivery(d, "later", method);
  const submit = () => d.cli("unsubscribe", address, "--purge", "--yes", "--preview-token", preview.preview_token);
  const receipt = await submit();
  assert.equal(receipt.status, "unsubscribed");
  assert.equal(receipt.archived_count, 1);
  assert.deepEqual(receipt.message_ids, [news]);
  await assert.rejects(submit(), /expired|already/);
  const { plan } = await d.request("PlanUnsubscribe", { message_ids: [direct, news] });
  assert.equal(plan.already_unsubscribed, true);
  await d.cli("unsubscribe", news, "--yes");
  const sent = (await readdir(join(d.rootDir, "spool"))).filter(name => name.startsWith("accepted-"));
  assert.equal(sent.length, 1);
  const inbox = await d.searchEnvelopes("from:" + address + " in:inbox");
  assert.deepEqual(inbox.map(m => m.id).sort(), [direct, later].sort());
});

test("purge without an unsubscribe method keeps messages unless explicitly reviewed for archive", async t => {
  const d = await fixture();
  t.after(d.stop);
  const address = "news@unit.test";
  const id = await delivery(d, "note");
  const cmd = (...flags) => d.cli("unsubscribe", address, "--purge", ...flags);
  const first = await cmd("--dry-run");
  const receipt = await cmd("--yes", "--preview-token", first.preview_token);
  assert.equal(receipt.status, "no_method");
  assert.equal(receipt.archived_count, 0);
  const next = await cmd("--dry-run", "--archive-on-no-method");
  const done = await cmd("--yes", "--preview-token", next.preview_token, "--archive-on-no-method");
  assert.equal(done.status, "archive_only");
  assert.deepEqual(done.message_ids, [id]);
});
