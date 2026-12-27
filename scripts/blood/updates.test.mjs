import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { writeFile, unlink } from "node:fs/promises";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import test from "node:test";
import { fixture } from "./daemon.mjs";

function digestToken(result) {
  const time = Buffer.alloc(8);
  time.writeBigInt64BE(BigInt(Date.parse(result.cut_at) / 1000));
  const hash = createHash("sha256").update(time);
  for (const id of result.message_ids.toSorted()) hash.update(id + "\0");
  return hash.digest("hex").slice(0, 16);
}

const lines = digest => [...digest.needs_a_look, ...digest.changed, ...digest.routine];
const from = (digest, key) => lines(digest).find(line => line.source_key === key);

async function ready(d) {
  const until = Date.now() + 30000;
  let previous;
  while (Date.now() < until) {
    const { deliveries } = await d.request("ListDeliveries", { filter: "all" });
    const { digest } = await d.request("GetUpdatesDigest", { mark_seen: false, expired: true });
    if (deliveries.length === 5 && from(digest, "spotify.com") && lines(digest).filter(x => x.tracker?.kind === "parcel").length === 2) {
      if (digest.selection_token === previous) return digest;
      previous = digest.selection_token;
    }
    await delay(125);
  }
  assert.fail("The synthetic digest did not become available");
}

test("digest and dismissal use the same frozen selection, including hidden sources", async t => {
  const d = await fixture(110);
  t.after(d.stop);
  const digest = await ready(d);
  const ids = lines(digest).flatMap(line => line.message_ids);
  assert.equal(ids.length, digest.message_count);
  assert.equal(new Set(ids).size, ids.length);
  const spotify = from(digest, "spotify.com");
  assert.equal(spotify.signal, "needs_you");
  assert.equal(spotify.numbers[0].raw, "£11.99");
  const source = ["source", "no-reply@spotify.com", "muted"];
  const tune = await d.cli("notices", ...source, "--dry-run");
  assert.equal(tune.prior, "every_digest");
  assert.equal(tune.source_key, "spotify.com");
  const initial = await d.cli("updates");
  assert.equal(initial.selection_token, digest.selection_token);
  assert.ok(from(initial, "spotify.com"));
  assert.deepEqual(await d.cli("notices", ...source), { ...tune, dry_run: false });
  const muted = await d.cli("updates");
  assert.equal(muted.message_count, digest.message_count - 1);
  assert.equal(muted.muted_total, 1);
  assert.equal(from(muted, "spotify.com"), undefined);
  const preview = await d.cli("notices", "let-go", "--dry-run");
  assert.ok(preview.hidden_count >= 1);
  assert.ok(preview.message_ids.includes(spotify.latest_message_id));
  assert.equal(preview.selection_token, digestToken(preview));
  assert.equal(preview.selection_token, muted.selection_token);
  assert.equal(preview.selection_token, digest.selection_token);
  await assert.rejects(d.request("LetGoDigest", { dry_run: false }), /preview/i);
  await assert.rejects(d.request("LetGoDigest", { dry_run: false, selection_token: "stale" }), /changed/i);
  assert.equal((await d.cli("updates")).selection_token, preview.selection_token);
  await d.cli("notices", "tune", "spotify.com", "every-digest");
  assert.ok(from(await d.cli("updates"), "spotify.com"));
});

test("fake provider rejection leaves the digest intact for a retry", async t => {
  const d = await fixture(110);
  t.after(d.stop);
  const first = await ready(d);
  const row = from(first, "spotify.com");
  const selection = { source_key: row.source_key };
  const { result } = await d.request("LetGoDigest", { ...selection, dry_run: true });
  assert.deepEqual(result.message_ids, row.message_ids);
  assert.equal(result.items[0].archived, 1);
  const block = join(d.rootDir, "spool", "mutation-reject");
  await writeFile(block, "");
  const apply = { ...selection, dry_run: false, selection_token: result.selection_token };
  const rejected = await d.request("LetGoDigest", apply);
  assert.equal(rejected.result.items[0].marked, false);
  assert.match(rejected.result.items[0].error, /retry/);
  assert.equal((await d.cli("notices")).selection_token, first.selection_token);
  await unlink(block);
  const retry = await d.request("LetGoDigest", apply);
  assert.deepEqual(retry.result.items, result.items);
});

test("undo restores both the archived mail and the digest", async t => {
  const d = await fixture(110);
  t.after(d.stop);
  const first = await ready(d);
  const row = from(first, "spotify.com");
  const selection = { source_key: row.source_key };
  const { result } = await d.request("LetGoDigest", { ...selection, dry_run: true });
  assert.deepEqual(result.message_ids, row.message_ids);
  assert.equal(result.items[0].archived, 1);
  const apply = { ...selection, dry_run: false, selection_token: result.selection_token };
  const done = await d.cli("notices", "let-go", "--source", "spotify.com");
  assert.equal(done.dry_run, false);
  assert.deepEqual(done.items, result.items);
  assert.equal(from(await d.cli("updates"), "spotify.com"), undefined);
  await assert.rejects(d.request("LetGoDigest", apply), /changed/i);
  const undo = { mutation_id: done.mutation_id };
  const { preview } = await d.request("UndoPreview", undo);
  assert.ok(preview.restores_desk_state);
  assert.equal(preview.targets[0].message_id, row.latest_message_id);
  await d.request("UndoMutation", undo);
  const restored = await d.cli("notices");
  assert.deepEqual(from(restored, "spotify.com"), row);
  const ids = digest => lines(digest).flatMap(line => line.message_ids).sort();
  assert.deepEqual(ids(restored), ids(first));
  assert.equal(restored.selection_token, first.selection_token);
});

test("seen state is per revision, and a conversation held by another mode stays in the inbox", async t => {
  const d = await fixture(110);
  t.after(d.stop);
  const digest = await ready(d);
  const line = from(digest, "spotify.com");
  const mark = { mode: "updates", account_id: line.account_id, row_id: line.id, revision: line.seen_revision };
  assert.equal(line.unread, true);
  await d.request("SetModeRowSeen", { ...mark, dry_run: true });
  assert.equal(from(await d.cli("notices"), line.source_key).unread, true);
  await d.request("SetModeRowSeen", { ...mark, dry_run: false });
  assert.equal(from(await d.cli("notices"), line.source_key).unread, false);
  const preview = await d.cli("notices", "let-go", "--dry-run");
  const held = preview.items.find(x => x.still_in?.includes("messages"));
  assert.ok(held);
  const args = { mode: "updates", thread_ids: [held.thread_id], todo_ids: [] };
  const before = await d.request("SetModeDone", { ...args, dry_run: true });
  assert.equal(before.items[0].archived, 0);
  assert.ok(before.items[0].still_in.includes("messages"));
  const actual = await d.request("SetModeDone", { ...args, dry_run: false });
  assert.deepEqual(actual.items, before.items);
  const undone = await d.request("UndoPreview", { mutation_id: actual.mutation_id });
  assert.equal(undone.preview.restores_desk_state, true);
  await d.request("UndoMutation", { mutation_id: actual.mutation_id });
  assert.equal((await d.cli("notices")).selection_token, digest.selection_token);
});
