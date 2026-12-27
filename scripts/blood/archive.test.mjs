import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { readdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { fixture } from "./daemon.mjs";

async function submitReview(daemon, fields) {
  let { operation } = await daemon.request("SubmitArchive", fields);
  assert(operation.accepted);
  const until = Date.now() + 30000;
  while (operation.running) {
    if (Date.now() > until) throw Error("Archive never finished");
    await delay(50);
    ({ operation } = await daemon.request("GetArchiveOperation", { identity: fields.identity }));
  }
  return operation;
}

function review(daemon, ids) {
  return {
    identity: { workspace: daemon.workspace, operation_id: randomUUID(), caller_id: randomUUID() },
    mutation: { mutation: "Archive", message_ids: ids },
  };
}

test("archive receipts bind a canonical selection, survive retries, and undo once", async t => {
  const daemon = await fixture();
  t.after(daemon.stop);
  const messages = await daemon.searchEnvelopes("is:inbox");
  const [first, second] = messages;
  const fields = review(daemon, [first.id, second.id, first.id]);
  const { operation } = await daemon.request("PreviewArchive", fields);
  assert.equal(operation.items.length, 2);
  assert.equal(operation.accepted, false);
  const submit = () => submitReview(daemon, { ...fields, review_id: operation.review_id });
  fields.mutation.message_ids = [first.id];
  await assert.rejects(submit());
  fields.mutation.message_ids = [second.id, first.id];
  const result = await submit();
  assert.ok(result.undo_available);
  assert.ok(result.items.every(row => row.state === "completed"));
  assert.equal(result.mutation_id, operation.mutation_id);
  assert.equal((await daemon.cli("count", "is:inbox")).count, messages.length - 2);
  await daemon.request("UndoMutation", { mutation_id: operation.mutation_id });
  assert.equal((await submit()).undo_available, false);
  assert.equal((await daemon.cli("count", "is:inbox")).count, messages.length);
});

test("a lost provider response stays uncertain without a second dispatch", async t => {
  const daemon = await fixture();
  t.after(daemon.stop);
  const spool = join(daemon.rootDir, "spool");
  const [m] = await daemon.searchEnvelopes("is:inbox");
  const fields = review(daemon, [m.id]);
  const { operation } = await daemon.request("PreviewArchive", fields);
  await writeFile(join(spool, "mutation-uncertain"), "");
  for (let i = 0; i < 2; i++) {
    const receipt = await submitReview(daemon, { ...fields, review_id: operation.review_id });
    assert.equal(receipt.items[0].state, "unknown");
  }
  assert.equal((await readdir(spool)).filter(x => x.startsWith("mutation-dispatched-")).length, 1);
});

test("a second CLI process submits the retained archive selection once even when more mail now matches", async t => {
  const d = await fixture();
  t.after(d.stop);
  const query = "is:inbox is:unread";
  const before = await d.cli("archive", "--search", query, "--dry-run");
  assert.equal(before.items.length, 1);
  assert.equal(before.accepted, false);
  const id = before.identity.operation_id;
  assert.deepEqual(before.identity.workspace, d.workspace);
  assert.equal((await d.cli("archive-operation", id)).review_id, before.review_id);
  assert.deepEqual((await d.cli("archive-operation")).map(o => o.identity.operation_id), [id]);
  const spool = join(d.rootDir, "spool");
  await writeFile(join(spool, "just-arrived.msg"), "Subject: Another sample\n\nPlease keep this one\n");
  await d.cli("sync", "--all", "--wait");
  assert.equal((await d.cli("count", query)).count, 2);
  const submit = () => d.cli("archive-operation", id, "--submit");
  const confirmed = await submit();
  assert.equal(confirmed.accepted, true);
  assert.equal(confirmed.undo_available, true);
  assert.equal(confirmed.items[0].state, "completed");
  assert.deepEqual(confirmed.identity, before.identity);
  assert.equal((await submit()).mutation_id, before.mutation_id);
  assert.equal((await readdir(spool)).filter(f => f.startsWith("mutation-dispatched-")).length, 1);
  const kept = await d.searchEnvelopes(query);
  assert.deepEqual(kept.map(item => item.subject), ["Another sample"]);
  await d.request("UndoMutation", { mutation_id: before.mutation_id });
  assert.equal((await d.cli("archive-operation", id)).undo_available, false);
  assert.equal((await d.cli("count", query)).count, 2);
  await assert.rejects(d.cli("archive-operation", "--submit"));
  await assert.rejects(d.cli("archive-operation", "../caller-id"));
});
