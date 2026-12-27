import { test } from "node:test";
import assert from "node:assert/strict";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { readFile } from "node:fs/promises";
import { fixture } from "./daemon.mjs";

async function profile(t) {
  const d = await fixture();
  t.after(d.stop);
  const db = new DatabaseSync(join(d.dataDir, "mxr-blood.db"));
  t.after(() => db.close());
  return { ...d, db };
}

test("diagnostics use the synced mailbox and repair a missing search row without losing mail", async t => {
  const d = await profile(t);
  const doctor = (...args) => d.cli("doctor", ...args);
  const report = await doctor("--check");
  assert.equal(report.healthy, true);
  assert.equal(report.data_stats.messages, d.status.total_messages);
  assert.ok(report.data_stats.unread_messages > 0);
  assert.ok(report.database_size_bytes > 0);
  assert.equal(report.sync_history[0].unfinished_syncs, 0);
  assert.ok(report.sync_history[0].finished_syncs >= 1);
  const preview = await doctor("--compact", "--dry-run");
  assert.equal(preview.compacted, false);
  assert.ok(preview.available_disk_bytes > 0);
  assert.equal(preview.required_disk_bytes, 2 * (preview.database_bytes - preview.reclaimable_bytes));
  const [m] = await d.searchEnvelopes("is:unread");
  d.db.prepare("DELETE FROM mail_index WHERE id=?").run(m.id);
  assert.equal((await doctor()).lexical_index_freshness, "stale");
  await assert.rejects(doctor("--check"));
  assert.equal((await doctor("--reindex", "--dry-run")).count, d.status.total_messages);
  assert.equal((await doctor()).healthy, false);
  await doctor("--reindex");
  assert.equal((await doctor("--check")).lexical_index_freshness, "current");
  await doctor("--recompute-link-counts");
  const after = await doctor("--compact");
  assert.equal(after.compacted, true);
  assert.equal(after.incremental_vacuum, true);
  assert.equal((await d.searchEnvelopes("is:unread"))[0].id, m.id);
  assert.equal((await doctor()).data_stats.messages, report.data_stats.messages);
  const { path } = await d.cli("bug-report", "--verbose", "--output", join(d.rootDir, "report.md"));
  const body = await readFile(path, "utf8");
  assert.match(body, /## Recent Sync History/);
  for (const value of [d.token, d.dataDir, m.subject, m.from.email, m.account_id]) {
    if (value) assert.ok(!body.includes(value));
  }
});

test("history filter, count and purge use the same bounds and keep the most recent 50 syncs", async t => {
  const d = await profile(t);
  const account = d.status.sync_statuses[0].account_id;
  const selected = { category_prefix: "sy", level: "info", search: "completed", since: 1 };
  const count = async () => (await d.request("CountEvents", selected)).count;
  const total = await count();
  assert.ok(total > 0);
  assert.equal((await d.cli("history", "--category-prefix", "sy", "--since", "1h", "--level", "info", "--search", "completed")).length, total);
  assert.equal((await d.request("ListEvents", { ...selected, limit: 10, offset: total })).entries.length, 0);
  assert.equal((await d.request("CountEvents", { ...selected, until: 1 })).count, 0);
  assert.ok((await d.request("ListEventCategories")).categories.includes("sync"));
  assert.equal((await d.cli("logs", "--no-follow", "--limit", "1")).target, "mxr.sync");
  await assert.rejects(d.cli("history", "--since", "nonsense"));
  d.db.exec("INSERT INTO event_log(timestamp,level,category,summary) VALUES(22,'info','sync','completed')");
  const insert = d.db.prepare("INSERT INTO sync_log(account,started,finished,error) VALUES(?,1,10,'timeout')");
  for (let i = 0; i < 55; i++) insert.run(account);
  const before = await d.cli("logs", "--purge", "--dry-run");
  assert.equal(before.purged_event_rows, 1);
  assert.ok(before.purged_sync_log_rows >= 5);
  assert.equal(await count(), total + 1);
  const result = await d.cli("logs", "--purge");
  assert.equal(result.purged_event_rows, before.purged_event_rows);
  assert.equal(result.purged_sync_log_rows, before.purged_sync_log_rows);
  assert.equal(await count(), total);
  const { report } = await d.request("GetDoctorReport");
  assert.equal(report.sync_history[0].recent_syncs, 50);
  assert.equal(report.sync_history[0].recurring_errors[0].message, "timeout");
  const inbox = (await d.request("ListLabels")).labels.find(l => l.provider_id === "INBOX");
  assert.equal((await d.cli("notify")).unread, inbox.unread_count);
});
