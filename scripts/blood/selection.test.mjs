import assert from "node:assert/strict";
import { mkdir, readFile, stat, writeFile } from "node:fs/promises";
import { join } from "node:path";
import test from "node:test";
import { fixture } from "./daemon.mjs";

test("routing a queue uses the same search and labels in preview and execution", async t => {
  const d = await fixture();
  t.after(d.stop);
  const query = "is:inbox is:unread";
  const [message] = await d.searchEnvelopes(query);
  const read = async () => (await d.request("ListEnvelopesByIds", { message_ids: [message.id] })).envelopes[0];
  const args = ["route", "--to", "product", "--from-queue", "INBOX", "--archive", "--search", query];
  const preview = await d.cli(...args, "--dry-run");
  assert.deepEqual(preview.message_ids, [message.id]);
  assert.equal(preview.selected_threads, 1);
  assert.equal(preview.selected_messages, 1);
  assert.equal(preview.messages[0].subject, message.subject);
  assert.deepEqual((await read()).label_provider_ids, message.label_provider_ids);
  const applied = await d.cli(...args, "--yes");
  assert.deepEqual(applied.message_ids, preview.message_ids);
  assert.equal(applied.action, preview.action);
  assert.equal(applied.result.succeeded, 1);
  const routed = await read();
  assert.match(routed.flags, /\bREAD\b/);
  assert(!routed.label_provider_ids.includes("INBOX"));
  assert(routed.label_provider_ids.includes("product"));
  const mutation_id = applied.result.mutation_id;
  assert.ok(mutation_id);
  await d.request("UndoMutation", { mutation_id });
  const restored = await read();
  assert(restored.label_provider_ids.includes("INBOX"));
  assert.doesNotMatch(restored.flags, /\bREAD\b/);
});

test("the open command limits a selection before invoking the system viewer", async t => {
  const d = await fixture();
  t.after(d.stop);
  const mock = join(d.rootDir, "viewer");
  await mkdir(mock);
  const log = join(mock, "opened");
  const viewer = process.platform === "darwin" ? "open" : "xdg-open";
  await writeFile(join(mock, viewer), '#!/bin/sh\nprintf "%s\\n" "$1" >> "$RECEIPTS"\n', { mode: 0o700 });
  const original = process.env;
  process.env = { ...original, PATH: mock, RECEIPTS: log };
  try {
    await assert.rejects(d.text("open", "--search", "is:inbox", "--limit", "2"), /--yes/);
    await assert.rejects(stat(log), { code: "ENOENT" });
    await d.text("open", "--search", "is:inbox", "--first");
    await d.text("open", "--search", "is:inbox", "--limit", "2", "--yes");
  } finally {
    process.env = original;
  }
  const paths = (await readFile(log, "utf8")).trim().split("\n");
  assert.equal(paths.length, 3);
  assert.equal(paths[0], paths[1]);
  assert.notEqual(paths[1], paths[2]);
  for (const path of paths) {
    assert(path.startsWith(join(d.dataDir, "browser")));
    assert((await readFile(path, "utf8")).length > 10);
  }
});
