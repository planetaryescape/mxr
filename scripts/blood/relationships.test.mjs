import assert from "node:assert/strict";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { fixture } from "./daemon.mjs";

test("contact profiles combine explicit commitments and requests found in sent mail", async t => {
  const d = await fixture(110);
  t.after(d.stop);
  const { envelopes } = await d.request("ListEnvelopes", { limit: 100, offset: 0 });
  const { account_id, id: message_id } = envelopes.find(m => m.flags.includes("SENT") && m.subject === "Launch checklist");
  assert.equal((await d.request("RebuildUserVoice", { account_id })).profile, null);
  assert.equal(await d.cli("voice"), null);
  const due_at = new Date(Date.now() + 86400000).toISOString().replace(/\.\d+Z$/, "Z");
  const args = { message_id, what: "Send the updated checklist", due_at };
  await d.request("GetDesk");
  const preview = await d.request("RecordPromise", { ...args, dry_run: true });
  const { email } = preview.commitment;
  const profile = async () => (await d.request("GetRelationshipProfile", { account_id, email })).profile;
  const until = Date.now() + 30000;
  let initial = await profile();
  while (initial?.open_commitments.length !== 2 && Date.now() < until) {
    await delay(200);
    initial = await profile();
  }
  const automatic = initial.open_commitments;
  assert.deepEqual(automatic.map(p => p.what), [
    "Could you check it with legal and let me know what changes on your side?",
    "Does it read right to both of you?",
  ]);
  assert(automatic.every(p => p.direction === "theirs" && p.who_owes === email));
  for (const promise of automatic) {
    const { context } = await d.request("GetThreadContext", { thread_id: promise.thread_id });
    assert.equal(context.promises.find(p => p.commitment.id === promise.id).owner, "Samir Patel");
  }
  const { commitment } = await d.request("RecordPromise", { ...args, dry_run: false });
  const { context } = await d.request("GetThreadContext", { thread_id: commitment.thread_id });
  assert.equal(context.promises.find(p => p.commitment.id === commitment.id).owner, "you");
  const live = await profile();
  assert.equal(live.email, email);
  assert.equal(live.style, undefined);
  assert.deepEqual(live.open_commitments.map(item => item.id), [commitment.id, ...automatic.map(item => item.id)]);
  assert.deepEqual(await d.cli("profile", email, "--rebuild"), live);
  const selection = { account_id, since_days: 90 };
  const scan = async dry_run => (await d.request("RebuildRelationshipProfiles", { ...selection, dry_run })).summary;
  const sample = await scan(true);
  assert(sample.contacts > 0);
  assert.equal(sample.model_calls, 0);
  assert.equal(sample.errors, 0);
  assert.deepEqual(await scan(false), { ...sample, dry_run: false });
  await d.request("ResolveCommitment", { commitment_id: commitment.id });
  assert.deepEqual(await profile(), initial);
});

test("cadence preserves the first watch date, and a send-time estimate can have no samples", async t => {
  const d = await fixture();
  t.after(d.stop);
  const account_id = d.status.sync_statuses[0].account_id;
  const email = "new-contact@example.org";
  const list = async () => (await d.request("ListCadenceWatch", { account_id })).entries;
  assert.deepEqual(await list(), []);
  await d.text("cadence", "watch", email, "--every", "1.5 weeks", "--note", "Check in");
  const [entry] = await list();
  assert.equal(entry.expected_days, 10.5);
  assert.equal(entry.note, "Check in");
  assert.deepEqual(await d.cli("cadence", "list"), [entry]);
  await d.request("WatchCadence", { account_id, email, expected_days: 4, allow_list_sender: false });
  assert.deepEqual(await list(), [{ account_id, email, expected_days: 4, added_at: entry.added_at }]);
  assert.deepEqual(await d.cli("cadence", "drift"), []);
  await assert.rejects(d.text("cadence", "watch", email, "--every", "0d"));
  await d.text("cadence", "unwatch", email.toUpperCase());
  assert.deepEqual(await list(), []);
  await assert.rejects(d.cli("send-time", email, "--at", "2000-01-01T10:00:00Z"));
  const slot = new Date(Date.now() + 14 * 86400000);
  slot.setUTCHours(10, 0, 0, 0);
  const proposed_at = slot.toISOString().replace(".000Z", "Z");
  const rec = await d.cli("send-time", email, "--at", proposed_at);
  assert.deepEqual(rec, {
    proposed_at, proposed_weekday: (slot.getUTCDay() + 6) % 7, proposed_hour: 10,
    recipient_rows: [{ email, sample_count: 0, best_windows: [] }],
    best_windows: [], confidence: "low",
  });
});
