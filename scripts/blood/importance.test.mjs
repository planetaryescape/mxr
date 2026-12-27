import assert from "node:assert/strict";
import { writeFile } from "node:fs/promises";
import { join } from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { fixture } from "./daemon.mjs";
import { modelFixture } from "./model.mjs";

test("Now keeps the newest alert, ignores unrelated words and hides a dismissal without filing mail", async t => {
  const d = await fixture();
  t.after(d.stop);
  const account_id = d.status.sync_statuses[0].account_id;
  const add = async (name, subject, age) => {
    const date = new Date(Date.now() - age * 1000).toISOString().replace(/\.\d+Z$/, "Z");
    await writeFile(join(d.rootDir, "spool", name + ".msg"), [
      "From: Airline <no-reply@carrier.example>", name === "read" ? "Labels: INBOX" : "Labels: INBOX, UNREAD", "Subject: " + subject,
      "Thread: " + name, "Date: " + date, "", "Your itinerary has changed.",
    ].join("\n"));
    return date;
  };
  await add("read", "Final notice", 20);
  await add("older", "Your flight was cancelled", 120);
  const newest = await add("newer", "Your flight was cancelled", 60);
  await add("other", "Your training was canceled", 55);
  await add("old", "Suspicious charge", 8 * 86400);
  await d.request("SyncNow", { account_id, background: false });
  const get = async () => (await d.request("GetNow", { account_id })).now;
  const deadline = Date.now() + 60000;
  let flights = [];
  do {
    const now = await get();
    flights = (now.breakthroughs ?? []).filter(item => item.sender_email === "no-reply@carrier.example");
    if (flights.length) break;
    await delay(500);
  } while (Date.now() < deadline);
  assert.equal(flights.length, 1);
  const alert = flights[0];
  assert.equal(alert.subject, "Your flight was cancelled");
  assert.equal(alert.level, "urgent");
  assert.equal(alert.source, "rule");
  assert.equal(alert.date, newest);
  const membership = async () => (await d.request("GetModeMembership", { thread_ids: [alert.thread_id] })).threads[0];
  assert.equal((await membership()).importance.reason, alert.why);
  assert.equal((await d.request("DismissImportance", { message_ids: [alert.message_id], thread_ids: [] })).kind, "Ack");
  assert.equal((await membership()).importance, undefined);
  assert((await membership()).in_inbox);
  assert(!(await get()).breakthroughs?.some(item => item.sender_email === alert.sender_email));
});

test("a delayed importance verdict cannot revive a dismissal and a routine notice cannot interrupt", async t => {
  let release;
  let started = false;
  const waiting = new Promise(resolve => { release = resolve; });
  const d = await modelFixture(t, { async respond({ body }) {
    if (!body.messages[0].content.includes("one alert list")) return "{}";
    const text = body.messages[1].content;
    if (text.includes("Subject: Your flight was cancelled")) {
      started = true;
      await waiting;
    }
    const incident = text.includes("Subject: Review of your credentials") || text.includes("Subject: Your flight was cancelled");
    return JSON.stringify({
      kind: incident ? "security_incident" : "access_notice",
      owner_must_act: true, harm_if_missed: "serious",
      reason: "Review  your  access!!!",
    });
  } });
  const account_id = d.status.sync_statuses[0].account_id;
  const subjects = ["Your flight was cancelled", "Review of your credentials", "Login from a new device"];
  for (const [i, subject] of subjects.entries()) {
    await writeFile(join(d.rootDir, "spool", "access-" + i + ".msg"), [
      "From: Notices <no-reply@access.example>", "Labels: INBOX, UNREAD", "Subject: " + subject,
      "Thread: access-" + i, "Date: " + new Date(Date.now() - 1000 * (i + 2)).toISOString().replace(/\.\d+Z$/, "Z"),
      "", "There has been activity on your account.",
    ].join("\n"));
  }
  await d.request("SyncNow", { account_id, background: false });
  const list = async () => (await d.request("ListEnvelopes", { limit: 30, offset: 0 })).envelopes;
  const rows = await list();
  const ids = subjects.map(subject => rows.find(row => row.subject === subject));
  const get = async i => (await d.request("GetModeMembership", { thread_ids: [ids[i].thread_id] })).threads[0].importance;
  const visible = async () => (await d.request("GetNow", { account_id })).now.breakthroughs?.some(row => row.message_id === ids[0].id);
  for (let i = 0; i < 200 && !(await visible()); i++) await delay(300);
  assert.equal(await visible(), true);
  await d.configure({ request_timeout_secs: 30 });
  try {
    for (let i = 0; i < 350 && !started; i++) await delay(200);
    assert.equal(started, true);
    assert.equal((await get(0)).breakthrough, true);
    await d.request("DismissImportance", { message_ids: [ids[0].id], thread_ids: [] });
  } finally {
    release();
  }
  for (let i = 0; i < 150 && (await get(2))?.source !== "model"; i++) await delay(200);
  assert.equal(await get(0), undefined);
  const incident = await get(1);
  assert.equal(incident.source, "model");
  assert.equal(incident.level, "urgent");
  assert.equal(incident.reason, "Review your access");
  assert.equal(incident.breakthrough, true);
  assert.equal((await get(2)).source, "model");
  assert.equal((await get(2)).breakthrough, false);
});
