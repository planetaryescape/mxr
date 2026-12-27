import { test } from "node:test";
import assert from "node:assert/strict";
import { readFile, appendFile } from "node:fs/promises";
import { setTimeout as delay } from "node:timers/promises";
import { join } from "node:path";
import { fixture } from "./daemon.mjs";

async function recorded() {
  const previous = process.env.MXR_ACTIVITY;
  process.env.MXR_ACTIVITY = "on";
  try {
    return await fixture();
  } finally {
    if (previous === undefined) delete process.env.MXR_ACTIVITY;
    else process.env.MXR_ACTIVITY = previous;
  }
}

test("the recorder stores approved fields, links live undo and excludes drafts and credentials from activity exports", async t => {
  const d = await recorded();
  t.after(d.stop);
  const [m] = await d.searchEnvelopes("is:unread");
  await d.cli("star", m.id, "--dry-run");
  const filter = { action_prefix: "mail." };
  const count = async () => (await d.request("CountActivity", { filter })).count;
  assert.equal(await count(), 0);
  const star = await d.cli("star", m.id, "--yes");
  const unstar = await d.cli("unstar", m.id, "--yes");
  assert.equal(await count(), 2);
  const first = await d.request("ListActivity", { filter, limit: 1 });
  assert.equal(first.entries[0].action, "mail.unstar");
  assert.equal(first.entries[0].tier, "important");
  assert.equal(first.entries[0].target_id, m.id);
  assert.equal(first.entries[0].source, "cli");
  assert.ok(first.next_cursor);
  const next = await d.request("ListActivity", { filter, cursor: first.next_cursor, limit: 1 });
  assert.equal(next.entries[0].action, "mail.star");
  assert.equal(next.next_cursor, null);
  assert.ok(star.result.mutation_id && unstar.result.mutation_id);
  assert.notEqual(star.result.mutation_id, unstar.result.mutation_id);
  assert.equal(first.entries[0].mutation_id, unstar.result.mutation_id);
  assert.equal(next.entries[0].mutation_id, star.result.mutation_id);
  const { result } = await d.cli("read", m.id, "--yes");
  assert.ok(result.mutation_id);
  const live = async () => (await d.request("ListActivity", { filter: { actions: ["mail.read"] } })).entries[0];
  assert.equal((await live()).mutation_id, result.mutation_id);
  await d.request("UndoMutation", { mutation_id: result.mutation_id });
  assert.equal((await live()).mutation_id, null);
  assert.equal((await d.request("GetStatus")).activity_write_errors, 0);
  await d.cli("compose", "--draft", "--subject", "Meeting", "--body", "Confidential mail contents", "--to", "reader@example.test");
  const account = { key: "out", name: "Outbound", email: "me@example.test", enabled: true,
    send: { type: "smtp", host: "localhost", username: "me", password_ref: "mxr/test", password: "private-test-password", port: 587 } };
  assert.equal((await d.request("UpsertAccountConfig", { account })).result.ok, true);
  const body = (await d.request("ExportActivity", { format: "ndjson", filter: {} })).body;
  assert.match(body, /Meeting/);
  assert.doesNotMatch(body, /Confidential mail contents|private-test-password/);
  const found = await d.request("ListActivity", { filter: { query: "Meeting" } });
  assert.equal(found.entries.length, 1);
  const id = found.entries[0].id;
  await assert.rejects(d.request("RedactActivity", { ids: [id], filter: {}, dry_run: false }));
  await assert.rejects(d.request("RedactActivity", { filter: { actions: "bad" }, dry_run: false }));
  await assert.rejects(d.request("RedactActivity", { filter: { action: null }, dry_run: false }));
  await assert.rejects(d.request("RedactActivity", { filter: { tiers: ["bad"] }, dry_run: false }));
  const redact = dry_run => d.request("RedactActivity", { ids: [id], dry_run });
  assert.equal((await redact(true)).count, 1);
  assert.equal((await redact(false)).count, 1);
  assert.equal((await d.request("ListActivity", { filter: { query: "Meeting" } })).entries.length, 0);
  const file = join(d.rootDir, "activity.csv");
  await d.request("ExportActivity", { format: "csv", path: file, filter: { include_redacted: true } });
  assert.doesNotMatch(await readFile(file, "utf8"), /Meeting|Confidential mail contents|private-test-password/);
  const tombstone = (await d.request("ListActivity", { filter: { include_redacted: true } })).entries.find(r => r.id === id);
  assert.equal(tombstone.redacted, true);
  assert.equal(tombstone.context, null);
  const stats = await d.request("ActivityStats", { since: 0, until: Date.now() + 1000, group_by: "action" });
  assert.ok(stats.buckets.some(b => b.key === "mail.star" && b.count === 1));
});

test("activity settings apply before recording, pause expires, presets survive reload and prune is scoped by tier", async t => {
  const d = await recorded();
  t.after(d.stop);
  await appendFile(join(d.configDir, "config.toml"), "\n[activity]\ntrack_search_queries=false\ntrack_subjects=false\n");
  assert.equal((await d.request("SetAccountIdentity", { key: "fake", tag: "Z" })).result.ok, true);
  const filter = { actions: ["search.run"] };
  const search = query => d.searchEnvelopes(query);
  const entries = async () => (await d.request("ListActivity", { filter })).entries;
  await search("privateproject");
  assert.doesNotMatch(JSON.stringify(await entries()), /privateproject/);
  await d.request("PauseActivity", { until_ts: Date.now() + 350 });
  await search("second");
  assert.equal((await entries()).length, 1);
  await delay(450);
  await search("third");
  assert.equal((await entries()).length, 2);
  await d.request("PauseActivity", {});
  await d.request("ResumeActivity");
  const slug = "searches";
  await d.request("UpsertSavedActivityFilter", { slug, name: "Searches", filter });
  assert.deepEqual((await d.request("GetSavedActivityFilter", { slug })).entry.filter, filter);
  assert.ok((await d.request("ListSavedActivityFilters")).entries[0].last_used_at);
  assert.equal((await d.request("DeleteSavedActivityFilter", { slug })).count, 1);
  const prune = dry_run => d.request("PruneActivity", { tier: "standard", before_ts: Date.now() + 1, dry_run });
  const preview = await prune(true);
  assert.ok(preview.count >= 2);
  assert.equal((await prune(false)).count, preview.count);
  assert.equal((await entries()).length, 0);
  assert.ok((await d.request("CountActivity", { filter: { tiers: ["important"] } })).count > 0);
});

test("MXR_ACTIVITY=off suppresses normal entries and pause markers", async t => {
  const previous = process.env.MXR_ACTIVITY;
  process.env.MXR_ACTIVITY = "off";
  let d;
  try {
    d = await fixture();
    t.after(d.stop);
  } finally {
    if (previous === undefined) delete process.env.MXR_ACTIVITY;
    else process.env.MXR_ACTIVITY = previous;
  }
  await d.searchEnvelopes("private words");
  await d.request("PauseActivity");
  await d.request("ResumeActivity");
  assert.equal((await d.request("CountActivity", { filter: {} })).count, 0);
});

test("activity CLI pages, replays, saves and clears only the selected rows", async t => {
  const d = await recorded();
  t.after(d.stop);
  const act = (...args) => d.cli("activity", ...args);
  const [m] = await d.searchEnvelopes("is:unread");
  const star = await d.cli("star", m.id, "--yes");
  const unstar = await d.cli("unstar", m.id, "--yes");
  const select = ["--source", "cli", "--action", "mail.star", "--action", "mail.unstar", "--since", "1h"];
  const page = await act("list", ...select, "--limit", "1");
  assert.equal(page.entries[0].action, "mail.unstar");
  const { ts, id } = page.next_cursor;
  assert.equal((await act("list", ...select, "--cursor", ts + "," + id)).entries[0].action, "mail.star");
  await act("saved", "save", "stars", "--name", "Stars", ...select);
  assert.equal((await act("saved", "open", "stars")).entries.length, 2);
  assert.equal((await act("recall", "past 1 day")).entries.length, (await act("status")).rows_last_30d);
  const replay = await act("replay", "--since", "7d");
  assert.equal(replay.at(-1).action, "mail.unstar");
  assert.equal((await act("top", "--limit", "1")).length, 1);
  assert.ok((await act("stats", "--group-by", "source")).some(x => x.key === "cli" && x.count >= 3));
  await assert.rejects(act("redact", "--yes"));
  await assert.rejects(act("redact", "--tier", "invalid", "--yes"));
  await assert.rejects(act("clear", "--last", "all", "--source", "cli", "--yes"));
  await assert.rejects(act("prune", "--before", "3Ω", "--yes"));
  const args = ["clear", "--last", "1h"];
  const preview = await act(...args, "--dry-run");
  assert.ok(preview.count > 0);
  assert.equal((await act(...args, "--yes")).count, preview.count);
  assert.equal((await act("list", ...select)).entries.length, 2);
  assert.equal((await act("redact", ...select, "--yes")).count, 2);
  assert.equal((await act("list", ...select)).entries.length, 0);
  assert.equal((await act("list", ...select, "--include-redacted")).entries.length, 2);
});
