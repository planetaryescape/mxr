import assert from "node:assert/strict";
import { readdir } from "node:fs/promises";
import { join } from "node:path";
import { test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { fixture } from "./daemon.mjs";

async function until(check) {
  for (let i = 0; i < 90; i++) {
    if (await check()) return;
    await delay(80);
  }
  assert.fail("Timed operation did not settle");
}

const soon = () => new Date(Date.now() + 1750).toISOString();

test("snooze preview, rescheduling, manual return and timed wake preserve the original labels", async t => {
  const d = await fixture();
  t.after(d.stop);
  const query = "is:inbox is:unread";
  const [original] = await d.searchEnvelopes(query);
  const preview = await d.cli("snooze", "--search", query, "--until", "in 1d", "--dry-run");
  assert.equal(preview[0].message_id, original.id);
  assert.equal((await d.cli("count", query)).count, 1);
  await d.cli("snooze", "--search", query, "--until", "in 1d", "--yes");
  assert.equal((await d.cli("count", query)).count, 0);
  assert.equal((await d.cli("count", "is:snoozed")).count, 1);
  await d.cli("unsnooze", "--all");
  assert.equal((await d.cli("count", query)).count, 1);
  await d.cli("snooze", original.id, "--until", "in 3h");
  const wake_at = soon();
  await d.request("Snooze", { message_id: original.id, wake_at });
  assert.equal((await d.cli("snoozed")).length, 1);
  await until(async () => !(await d.request("ListSnoozed")).snoozed.length);
  assert.deepEqual((await d.searchEnvelopes(query))[0].label_provider_ids, original.label_provider_ids);
});

test("reminders put unanswered mail in reply later once, with the same search marker", async t => {
  const d = await fixture();
  t.after(d.stop);
  const [m] = await d.searchEnvelopes("is:unread");
  await d.cli("replies", "add", m.id);
  assert.equal((await d.cli("replies"))[0].id, m.id);
  await d.cli("replies", "remove", m.id);
  assert.equal((await d.cli("replies")).length, 0);
  await d.request("SetAutoReminder", { sent_message_id: m.id, remind_at: soon() });
  await until(async () => (await d.request("ListReplyQueue")).messages.length === 1);
  assert.equal((await d.searchEnvelopes("is:reply-later"))[0].id, m.id);
  assert.equal(d.events.filter(x => x.event === "ReminderTriggered").length, 1);
});

test("scheduled sends check reviewed revisions, keep cancelled drafts and submit exactly once", async t => {
  const d = await fixture();
  t.after(d.stop);
  const write = subject => d.cli("compose", "--draft", "--to", "reader@example.test", "--subject", subject, "--body", "Meet Friday");
  const first = await write("Hold");
  const second = await write("Send");
  const send_at = soon();
  const schedule = (draft, extra) => d.request("ScheduleSend", { draft_id: draft.draft_id, send_at, expected_revision: draft.revision, ...extra });
  await assert.rejects(schedule(first, { expected_revision: 0 }));
  await schedule(first, { undo_window: true });
  const [held] = await d.cli("drafts", "scheduled");
  assert.ok(Date.parse(held.send_at) - Date.now() > 50000);
  await d.cli("unsend", first.draft_id);
  assert.equal((await d.cli("drafts")).length, 2);
  await schedule(first);
  await d.cli("drafts", "edit", first.draft_id, "--subject", "Edited");
  await schedule(second);
  const spool = join(d.rootDir, "spool");
  const receipts = async () => (await readdir(spool)).filter(f => f.startsWith("accepted-"));
  await until(async () => (await receipts()).length > 0);
  const [blocked] = await d.cli("drafts", "scheduled");
  assert.equal(blocked.draft_id, first.draft_id);
  assert.match(blocked.last_attempt_outcome, /revision/);
  assert.equal((await receipts()).length, 1);
  await d.cli("unsend", first.draft_id);
  assert.deepEqual((await d.cli("drafts")).map(x => x.subject), ["Edited"]);
});
