import assert from "node:assert/strict";
import test from "node:test";
import { writeFile } from "node:fs/promises";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { fixture } from "./daemon.mjs";

test("search returns one page with the same ranks and ids across JSON, JSONL, CSV and ids", async t => {
  const d = await fixture();
  t.after(d.stop);
  const query = "is:inbox";
  const args = ["search", query, "--limit", "2", "--offset", "1", "--sort", "date", "--explain"];
  const page = await d.cli(...args);
  assert.deepEqual(page.paging, { limit: 2, offset: 1, total: 4, has_more: true, next_offset: 3 });
  assert.equal(page.explain.lexical_candidates, 2);
  assert.equal(page.explain.executed_mode, "lexical");
  assert.equal(page.results.length, 2);
  assert.deepEqual(page.explain.results.map(r => r.message_id), page.results.map(r => r.message_id));
  for (const hit of page.results) {
    assert.deepEqual(Object.keys(hit).sort(), ["date", "from", "keywords", "message_id", "read", "score", "starred", "subject"]);
    assert.equal(hit.score, Math.fround(Date.parse(hit.date) / 1000));
    assert.match(hit.date, /\+00:00$/);
  }
  const { stdout, stderr } = await d.command(...args, "--format", "jsonl");
  assert.deepEqual(stdout.trim().split("\n").map(line => JSON.parse(line)), page.results);
  const trailer = JSON.parse(stderr.trim().split("\n").at(-1));
  assert.deepEqual(trailer, { paging: page.paging, explain: page.explain });
  const csv = await d.command(...args, "--format", "csv");
  assert(csv.stdout.startsWith("message_id,from,subject,date,read,starred,score\n"));
  assert.deepEqual(JSON.parse(csv.stderr.trim().split("\n").at(-1)), trailer);
  const ids = await d.text(...args.slice(0, -1), "--format", "ids");
  assert.deepEqual(ids.trim().split("\n"), page.results.map(r => r.message_id));
  const explained = await d.text(...args, "--format", "ids");
  assert.match(explained, /\nExplain\nrequested=lexical executed=lexical/);
  assert.match(explained, /lexical_rank=Some\(2\) dense_rank=None/);
  const last = await d.cli("search", query, "--limit", "2", "--offset", "3");
  assert.equal(last.results.length, 1);
  assert.equal(last.paging.has_more, false);
  assert.equal(last.paging.next_offset, null);
  assert.equal(last.explain, null);
  await assert.rejects(d.cli("search", ""), /Search query required/);
  await assert.rejects(d.cli("search", query, "--sort", "oldest"));
});

test("relevance uses per-field frequencies, exact addresses, phrases and token distance", async t => {
  const d = await fixture(110);
  t.after(d.stop);
  const search = async query => (await d.request("Search", {
    query, mode: "lexical", sort: "Relevance", limit: 60, offset: 0, explain: true, limit_from_config: false,
  })).results;
  const [launch] = await search("launch");
  const [subject] = await search("subject:launch");
  const [body] = await search("body:launch");
  const [phrase] = await search('"launch checklist"');
  assert.equal(subject.message_id, launch.message_id);
  assert.equal(body.message_id, launch.message_id);
  assert(Math.abs(launch.score - 22.081274) < 0.00001);
  assert(Math.abs(subject.score - 4.952088) < 0.00001);
  assert(Math.abs(body.score - 6.9809) < 0.0001);
  assert(Math.abs(phrase.score - launch.score * 2) < 0.00001);
  assert.deepEqual(await search("checklist AROUND 1 launch"), []);
  assert.deepEqual(await search("checklist AROUND 2 launch"), [phrase]);
  assert.deepEqual(await search("from:samir"), []);
  assert.equal((await search("from:samir@launchpad.example")).length, 2);
  const synonyms = await search("{subject:launch subject:boiler}");
  assert(synonyms.length > 1);
  assert.deepEqual(await search("subject:(launch OR boiler)"), synonyms);
  assert.deepEqual(await search("has:calendar"), await search("has:invite"));
  assert.equal((await search("has:links")).length, 9);
  assert.equal((await search("size:>20")).length, 60);
  await assert.rejects(search("has:unknown"), /unknown filter/);
});

test("only branches that explicitly select hidden mail can include it in a preview", async t => {
  const d = await fixture();
  t.after(d.stop);
  const account_id = d.status.sync_statuses[0].account_id;
  const topic = "cumuluswalk";
  const sender = "ada@example.test";
  const names = ["keep", "removed", "junk", "elsewhere", "hidden"];
  for (const [i, name] of names.entries()) {
    const from = i < 3 ? sender : "grace@example.test";
    const date = new Date(Date.now() - (i + 1) * 10000).toISOString().split(".")[0] + "Z";
    await writeFile(join(d.rootDir, "spool", name + ".msg"), [
      "Subject: " + topic + " " + name, "From: " + from, "Date: " + date, "Labels: UNREAD, INBOX", "", name,
    ].join("\n"));
  }
  await d.request("SyncNow", { account_id, background: false });
  const search = async query => (await d.request("Search", {
    query, sort: "Relevance", limit: 60, offset: 0, explain: false, limit_from_config: false,
  })).results.map(hit => hit.message_id);
  const until = Date.now() + 30000;
  while ((await search(topic)).length !== names.length) {
    if (Date.now() > until) throw Error("New messages did not reach the search index");
    await delay(200);
  }
  const ids = {};
  for (const name of names) [ids[name]] = await search(topic + " " + name);
  const changes = [["Trash", [ids.removed, ids.hidden]], ["Spam", [ids.junk]]];
  for (const [mutation, message_ids] of changes) {
    const result = await d.request("Mutation", { mutation, message_ids });
    assert.equal(result.result.succeeded, message_ids.length);
  }
  const normal = [ids.keep, ids.elsewhere];
  while ((await search(topic)).length !== normal.length) {
    if (Date.now() > until) throw Error("New flags did not reach the search index");
    await delay(200);
  }
  const query = topic + " (label:TRASH OR from:" + sender + ")";
  const expected = new Set([ids.keep, ids.removed, ids.hidden]);
  assert.deepEqual(new Set(await search(topic)), new Set(normal));
  assert.deepEqual(new Set(await search("in:anywhere " + topic)), new Set(Object.values(ids)));
  assert.deepEqual(await search(topic + " (in:trash OR from:" + sender + ")"), [ids.keep]);
  assert.deepEqual(await search(topic + " (from:" + sender + " OR in:spam)"), [ids.keep]);
  assert.deepEqual(new Set(await search(query)), expected);
  assert.deepEqual(new Set(await search(topic + " (from:" + sender + " OR label:SPAM)")), new Set([ids.keep, ids.junk]));
  assert.equal((await d.cli("count", query)).count, expected.size);
  const preview = await d.cli("archive", "--search", query, "--dry-run");
  assert.deepEqual(new Set(preview.items.map(row => row.message_id)), expected);
  assert.deepEqual(new Set(await search(query)), expected);
});
