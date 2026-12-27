import assert from "node:assert/strict";
import { writeFile } from "node:fs/promises";
import { join } from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { fixture } from "./daemon.mjs";
import { modelFixture } from "./model.mjs";

async function billing(t, shared) {
  const d = shared ?? await fixture();
  if (!shared) t.after(d.stop);
  const account_id = d.status.sync_statuses[0].account_id;
  const start = Date.now() - 7200000;
  let number = 0;
  const add = async (subject, body) => {
    const stem = "receipt" + ++number;
    await writeFile(join(d.rootDir, "spool", stem + ".msg"), [
      "From: Supplier Ltd <billing@supplier.example>",
      "To: client@example.org",
      "Labels: INBOX, UNREAD",
      "Thread: storage",
      "Subject: " + subject,
      "Date: " + new Date(start + number * 60000).toISOString().replace(/\.\d+Z$/, "Z"),
      "", body,
    ].join("\n"));
    await d.request("SyncNow", { account_id, background: false });
    const { envelopes } = await d.request("ListEnvelopes", { account_id, limit: 50, offset: 0 });
    const letter = envelopes.find(row => row.subject === subject);
    assert.ok(letter, subject);
    return letter.id;
  };
  const source = await add("Storage costs", "Storage charges for last month are now available.");
  const { change } = await d.request("CreateTodo", { message_id: source, title: "Pay storage charges", kind: "bill", dry_run: false });
  const todo_id = change.changed[0].id;
  const read = async () => (await d.request("GetTodo", { todo_id })).todo;
  const until = async predicate => {
    const limit = Date.now() + 20000;
    do {
      const task = await read();
      if (predicate(task.resolution)) return task.resolution;
      await delay(150);
    } while (Date.now() < limit);
    throw new Error("Timed out waiting for payment evidence");
  };
  const resolve = async (suggestion_id, action, dry_run = false) =>
    (await d.request("ResolveTodoSuggestion", { todo_id, suggestion_id, action, dry_run })).change;
  return { d, add, read, until, resolve, todo_id };
}

test("the receipt quote survives a preview, acceptance and undo, with one change per acceptance", async t => {
  const { d, add, read, until, resolve, todo_id } = await billing(t);
  const quote = "Thank you for your payment of the storage charges.";
  const receipt = await add("Your latest receipt", "Hello,\n" + quote + "\nKind regards");
  const offer = await until(s => s?.status === "pending");
  assert.equal(offer.source_method, "rule");
  assert.equal(offer.message_id, receipt);
  assert.equal(offer.quote_location, "body");
  assert.equal(offer.quote, quote);
  const preview = await d.cli("todo", "resolve", todo_id, offer.id);
  assert(preview.dry_run);
  assert.equal(preview.changed[0].state, "done");
  assert.equal(preview.changed[0].resolution.status, "pending");
  assert.equal((await resolve(offer.id, "accept", true)).changed[0].resolution.status, "accepted");
  assert.equal((await read()).state, "open");
  await resolve(offer.id, "accept");
  assert.equal((await read()).state, "done");
  assert.deepEqual((await resolve(offer.id, "accept")).changed, []);
  assert.equal((await resolve(offer.id, "undo", true)).changed[0].state, "open");
  assert.equal((await read()).state, "done");
  await resolve(offer.id, "undo");
  const restored = await read();
  assert.equal(restored.state, "open");
  assert.equal(restored.resolution.status, "undone");
  await assert.rejects(resolve(offer.id, "accept"));
});

test("newer evidence supersedes a receipt and a manual edit blocks a stale offer", async t => {
  const { d, add, until, resolve, todo_id } = await billing(t);
  await add("Payment received for storage charges", "Received.");
  const first = await until(s => s?.status === "pending");
  await add("Payment failed for storage charges", "Please check.");
  await until(s => !s);
  await assert.rejects(resolve(first.id, "accept"), /no longer current/);
  const receipt = await add("Receipt for storage charges", "Funds received.");
  const latest = await until(s => s?.message_id === receipt);
  await d.request("UpdateTodo", { todo_id, edits: [{ field: "title", value: "Check storage charges" }], dry_run: false });
  await assert.rejects(resolve(latest.id, "accept"), /changed after/);
  assert.equal((await resolve(latest.id, "dismiss", true)).changed[0].resolution.status, "dismissed");
  assert.equal((await resolve(latest.id, "dismiss")).action, "resolution_dismiss");
});

test("a later message can propose a new deadline but only the owner can apply it", async t => {
  const quote = "We moved the storage charge deadline to next Friday.";
  const d = await modelFixture(t, { respond({ body }) {
    if (!body.messages[0].content.startsWith("Review one later email")) return "{}";
    return JSON.stringify({ action: "revise_date", quote, due_words: "next Friday" });
  } });
  const { add, until, read, resolve } = await billing(t, d);
  await d.configure();
  const message = await add("An extended payment window", quote);
  const offer = await until(s => s?.status === "pending");
  assert.equal(offer.source_method, "model");
  assert.equal(offer.message_id, message);
  assert.equal(offer.quote, quote);
  assert.equal(offer.proposed_due_words, "next Friday");
  assert.ok(Date.parse(offer.proposed_due_at) > Date.parse(offer.source_date));
  assert.equal((await read()).due_at, undefined);
  assert.equal((await resolve(offer.id, "accept", true)).changed[0].due_at, offer.proposed_due_at);
  assert.equal((await read()).due_at, undefined);
  await resolve(offer.id, "accept");
  assert.equal((await read()).due_at, offer.proposed_due_at);
  await resolve(offer.id, "undo");
  assert.equal((await read()).due_at, undefined);
});


test("a response for an edited task is stale and a fabricated quote cannot become a suggestion", async t => {
  let unblock;
  const waiting = new Promise(resolve => { unblock = resolve; });
  const quote = "We have addressed this with the storage team.";
  const titles = [];
  const d = await modelFixture(t, { async respond({ body }) {
    if (!body.messages[0].content.startsWith("Review one later email")) return "{}";
    const text = body.messages[1].content;
    if (!text.includes(quote)) return JSON.stringify({ action: "none" });
    titles.push(text.match(/TASK: ([^\n]+)/)[1]);
    if (titles.length === 1) {
      await waiting;
      return JSON.stringify({ action: "complete", quote });
    }
    return JSON.stringify({ action: "complete", quote: "Your new charges are paid in full." });
  } });
  const { add, read, todo_id } = await billing(t, d);
  await d.configure({ request_timeout_secs: 20 });
  await add("Supplier follow-up", quote);
  const waitFor = async n => {
    for (let i = 0; i < 500 && titles.length < n; i++) {
      assert.equal((await read()).resolution, undefined);
      await delay(150);
    }
    assert.ok(titles.length >= n, JSON.stringify(titles));
  };
  try {
    await waitFor(1);
    await d.request("UpdateTodo", { todo_id, edits: [{ field: "title", value: "Review the new storage charges" }], dry_run: false });
  } finally {
    unblock();
  }
  await waitFor(2);
  await delay(250);
  assert.deepEqual(titles, ["Pay storage charges", "Review the new storage charges"]);
  const task = await read();
  assert.equal(task.state, "open");
  assert.equal(task.resolution, undefined);
});
