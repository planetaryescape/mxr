import assert from "node:assert/strict";
import { readdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import test from "node:test";
import { fixture } from "./daemon.mjs";

const sent = async d => (await readdir(join(d.rootDir, "spool"))).filter(file => file.startsWith("accepted-"));
const samir = "samir@launchpad.example";
const jon = "jon@papertrail.example";

test("Messages groups topics by person, distinguishes history and waiting, and keeps filter totals before limits", async t => {
  const d = await fixture(110);
  t.after(d.stop);
  const mine = await d.cli("messages", "list", "--turn", "mine");
  assert.equal(mine.matched, 4);
  assert.deepEqual(mine.your_turn_split, { write_with: 3, others: 1 });
  const { messages: history } = await d.request("ListMessages", { turn: "all", limit: 100 });
  assert.equal(history.matched, 8);
  assert.equal(history.row_count, mine.matched);
  const { messages: waiting } = await d.request("ListMessages", { filter: { turn: "theirs" }, limit: 1 });
  assert.equal(waiting.matched, 3);
  assert.equal(waiting.recent_total, 3);
  assert.equal(waiting.recent.length, 1);
  const member = history.your_turn.find(row => row.person.id === samir);
  assert.deepEqual(member.topics.map(t => t.state), ["your_turn", "waiting"]);
  const group = history.recent.find(row => row.kind === "group");
  const page = await d.cli("messages", "person", samir);
  assert.equal(page.conversation.composer.reply_to_message_id, member.topics[0].reply_to_message_id);
  assert.equal(page.conversation.composer.reply_all, false);
  const letter = page.conversation.messages.at(-1);
  assert(letter.trimmed.quote && letter.trimmed.signature);
  assert(!letter.text.includes("Head of Partnerships"));
  assert(letter.text.includes("legal this\nmorning"));
  const shared = await d.cli("messages", "show", group.id);
  assert(shared.conversation.composer.reply_all);
  assert.equal(shared.conversation.thread_id, group.topics[0].thread_id);
  assert.equal((await d.cli("messages", "person", samir, "--topic", member.topics[1].thread_id)).conversation.state, "waiting");
  const ids = (await d.text("messages", "list", "--format", "ids")).trim().split("\n");
  assert.deepEqual(ids, mine.your_turn.map(row => row.id));
  assert.match(await d.text("messages", "person", samir, "--format", "table"), /Reply to Samir/);
});

test("merge and split select all linked addresses, allow a new primary, and leave previewed people intact", async t => {
  const d = await fixture(110);
  t.after(d.stop);
  const account = (await d.cli("messages", "person", samir)).row.account_id;
  const merge = (...args) => d.cli("messages", "merge", "--account", account, ...args);
  const third = "alias@papertrail.example";
  const preview = await merge(samir, jon, third, jon, "--dry-run");
  assert.deepEqual(preview.changed, [jon, third]);
  assert.equal((await d.cli("messages", "person", jon)).row.person.id, jon);
  const merged = await merge(samir, jon, third);
  assert.equal(merged.thread_count, preview.thread_count);
  assert.deepEqual(merged.person, preview.person);
  assert.equal((await d.cli("messages", "person", third)).row.person.id, samir);
  await assert.rejects(merge(samir, jon), /already/);
  const split = (...args) => d.cli("messages", "split", "--account", account, samir, ...args);
  const check = await split("--dry-run");
  assert.equal((await d.cli("messages", "person", jon)).row.person.id, samir);
  assert.deepEqual((await split()).person, check.person);
  assert.deepEqual((await d.cli("messages", "person", jon)).row.person.addresses, [third, jon]);
  assert.deepEqual((await d.cli("messages", "person", samir)).row.person.addresses, [samir]);
});

async function prepare(d) {
  const page = await d.cli("messages", "person", samir);
  const thread_id = page.conversation.thread_id;
  const plan = await d.cli("messages", "ack", thread_id, "--dry-run");
  assert.equal(plan.text, "Hi Samir,\n\nGot it, thanks.\n\nAlex");
  assert.equal(plan.to[0].email, samir);
  assert.equal(plan.html, "<p>Hi Samir,</p>\n<p>Got it, thanks.</p>\n<p>Alex</p>");
  assert.equal(plan.countdown_seconds, 5);
  assert.equal((await sent(d)).length, 0);
  return { thread_id, dry_run: false, preview_token: plan.preview_token, expect_text: plan.text };
}

test("acknowledgements require the exact preview and cannot send twice", async t => {
  const d = await fixture(110);
  t.after(d.stop);
  const request = await prepare(d);
  const ack = changes => d.request("AckMessage", { ...request, ...changes });
  await assert.rejects(ack({ preview_token: "" }), /preview/);
  await assert.rejects(ack({ expect_text: "Changed" }), /changed/);
  await assert.rejects(ack({ preview_token: "1.outdated" }), /minute/);
  assert.equal((await sent(d)).length, 0);
  const result = await ack({});
  assert(result.ack.sent_message_id);
  assert.equal(result.ack.text, request.expect_text);
  await assert.rejects(ack({}));
  await assert.rejects(ack({ dry_run: true }));
  assert.equal((await sent(d)).length, 1);
});

test("an acknowledgement whose receipt was lost keeps its claim and refuses retries", async t => {
  const d = await fixture(110);
  t.after(d.stop);
  const request = await prepare(d);
  await writeFile(join(d.rootDir, "spool", "send-uncertain"), "");
  await assert.rejects(d.request("AckMessage", request), /outcome|waiting/);
  await assert.rejects(d.request("AckMessage", { thread_id: request.thread_id, dry_run: true }), /outcome|waiting/);
  await assert.rejects(d.request("AckMessage", request));
  assert.equal((await sent(d)).length, 1);
});
