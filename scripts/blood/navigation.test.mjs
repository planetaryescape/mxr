import assert from "node:assert/strict";
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import test from "node:test";
import { fixture } from "./daemon.mjs";

test("key edits preserve other settings and report conflicts before saving", async t => {
  const d = await fixture();
  t.after(d.stop);
  const file = join(d.configDir, "keys.toml");
  const original = "# original\nsingle_keys = false\n";
  await writeFile(file, original);
  const action = "mail.archive";
  const explain = key => d.cli("keys", "explain", key, "--context", "list");
  const preview = await d.cli("keys", "set", action, "%", "--dry-run");
  assert.equal(preview.saved, false);
  assert.deepEqual(preview.action.keys, ["%"]);
  assert.equal(preview.single_keys, false);
  for (const key of ["s", "Mod+w", "Ctrl+i", "g a b"]) {
    const { update } = await d.request("UpdateKeys", { change: { kind: "set_action", id: action, keys: [key] }, dry_run: false });
    assert(!update.saved);
    assert(update.problems.length);
  }
  assert.equal(await readFile(file, "utf8"), original);
  assert((await d.cli("keys", "set", action, "%")).saved);
  assert((await readFile(file, "utf8")).includes(original));
  const bound = (await explain("%")).filter(k => k.action === action);
  assert.deepEqual(bound.map(k => k.client), ["tui", "web"]);
  assert(bound.every(k => k.custom && k.off));
  assert((await d.cli("keys", "single-keys", "on")).saved);
  assert.deepEqual((await d.cli("keys", "reset", action)).action.keys, ["e"]);
  assert((await explain("e")).some(k => k.action === action && !k.custom && !k.off));
  assert.deepEqual((await d.cli("keys", "check")).problems, []);
});

test("guide aliases, shared hint timestamps and next-time receipts are profile-local", async t => {
  const d = await fixture();
  t.after(d.stop);
  const guides = async mode => (await d.request("GetModeGuide", { mode })).guides;
  assert.deepEqual((await guides()).map(g => g.mode), ["now", "messages", "todo", "updates", "reading", "archive"]);
  for (const alias of ["to do", "Todos", "TODO"]) assert.equal((await guides(alias))[0].mode, "todo");
  const mark = (hint, seen) => d.request("SetHintSeen", { hint, seen });
  const hits = (await mark("done_here", true)).guides;
  assert.deepEqual(hits.map(g => g.mode), ["now", "messages"]);
  const hint = g => g.hints.find(h => h.id === "done_here");
  assert(hint(hits[0]).seen_at);
  assert.equal(hint(hits[1]).seen_at, hint(hits[0]).seen_at);
  assert.deepEqual((await mark("done_here", true)).guides, hits);
  assert((await mark("done_here", false)).guides.every(g => !hint(g).seen && !hint(g).seen_at));
  assert((await mark("next-time.mail.archive", true)).newly_seen);
  assert(!(await mark("next-time.mail.archive", true)).newly_seen);
  assert(!(await mark("next-time.mail.archive", false)).newly_seen);
  await assert.rejects(mark("next-time.no-such-key", true));
  await assert.rejects(guides("unknown"));
  assert.deepEqual(await d.cli("modes", "explain", "notices"), await guides("updates"));
  assert((await d.cli("modes", "hint", "messages.topics"))[0].hints.find(h => h.id === "messages.topics").seen);
});

test("batched thread previews deduplicate requested ids and omit unknown threads", async t => {
  const d = await fixture(110);
  t.after(d.stop);
  const mail = (await d.request("ListEnvelopes", { limit: 100, offset: 0 })).envelopes;
  const ids = [...new Set(mail.map(m => m.thread_id))].reverse().slice(0, 7);
  const thread_ids = [ids[0], "00000000-0000-4000-8000-000000000000", ...ids, ids[2]];
  const { previews } = await d.request("GetThreadPreviews", { thread_ids });
  assert.deepEqual(previews.map(p => p.thread_id), ids);
  for (const p of previews) {
    const messages = mail.filter(m => m.thread_id === p.thread_id);
    assert.equal(p.message_count, messages.length);
    assert.equal(p.unread_count, messages.filter(m => !m.flags.includes("READ")).length);
    assert.equal(p.has_attachments, messages.some(m => m.has_attachments));
    assert.equal(p.subject, messages.map(m => m.subject).sort()[0]);
  }
  const cliPreviews = previews.map(p => ({ ...p, snippet: p.snippet.replace(/[\n\r\t]/g, " ") }));
  assert.deepEqual(await d.cli("thread-preview", ...thread_ids), cliPreviews);
  assert.deepEqual((await d.text("thread-preview", ...thread_ids, "--format", "ids")).trim().split("\n"), ids);
  await assert.rejects(d.request("GetThreadPreviews", { thread_ids: [] }));
});
