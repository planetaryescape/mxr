import assert from "node:assert/strict";
import { writeFile, readFile, stat } from "node:fs/promises";
import { join } from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { fixture } from "./daemon.mjs";

async function receipts(t) {
  const d = await fixture();
  t.after(d.stop);
  const account_id = d.status.sync_statuses[0].account_id;
  const now = new Date();
  const month = now.getUTCMonth() - (now.getUTCDate() < 10 ? 1 : 0);
  const issued = (shift, day = 10) => new Date(Date.UTC(now.getUTCFullYear(), month + shift, day, 8)).toISOString().replace(".000", "");
  const add = (name, date, subject, body) => writeFile(join(d.rootDir, "spool", name + ".msg"), [
    "Labels: INBOX, UNREAD", "From: Cloud Tasks <bills@cloudtasks.example>", "Subject: " + subject, "Date: " + date, "", body,
  ].join("\n"));
  const sync = () => d.request("SyncNow", { account_id, background: false });
  for (const [index, total] of ["7.50", "7.50", "8.50", "8.50"].entries()) {
    await add("bill" + index, issued(index - 3), "Your receipt #CT-840" + index, "Total paid: GBP " + total);
  }
  await sync();
  const list = (max = 20, offset = 0) => d.request("ListRecords", { account_id, filter: { issuer: "Cloud Tasks" }, limit: max, offset });
  const until = Date.now() + 60000;
  while ((await list()).ledger.matching < 4) {
    if (Date.now() > until) throw Error("Records scanner did not file four monthly receipts");
    await delay(300);
  }
  return { d, list, add, sync, issued };
}

test("Records keeps totals across pages, ranks references, and previews fixes against stored evidence", async t => {
  const { d, list } = await receipts(t);
  const page = (await list(1, 1)).ledger;
  assert.equal(page.matching, 4);
  assert.equal(page.records.length, 1);
  assert.equal(page.months.length, 4);
  assert.equal(page.issuer.totals[0].minor, 3200);
  const ref = await d.cli("records", "ask", "Cloud Tasks ref");
  assert.equal(ref.answer.copy, "CT-8403");
  assert.equal(ref.answer.provenance.source, "rule");
  const match = await d.cli("records", "ask", "Cloud Tasks", "--limit", "1", "--offset", "2");
  assert.equal(match.mode, "list");
  assert.equal(match.list.count, 4);
  assert.equal(match.list.records[0].reference, "CT-8401");
  const id = ref.answer.record.id.slice(4, 18);
  const fix = (...args) => d.cli("records", "fix", id, ...args);
  const get = () => d.cli("records", "show", id);
  assert.equal((await fix("amount=£15.12", "--dry-run")).records[0].amount.minor, 1512);
  assert.equal((await get()).amount.minor, 850);
  assert.equal((await fix("amount=£15.12")).undo.kind, "clear_fields");
  assert.equal((await get()).fields.find(f => f.field === "amount").source, "user");
  assert.equal((await fix("--confirm-all")).records[0].checked, true);
  assert.equal((await fix("--clear", "amount")).records[0].amount.minor, 850);
  const rename = await fix("issuer=Cloud Software", "--sender", "--dry-run");
  assert.equal(rename.records.length, 4);
  assert.equal((await list()).ledger.matching, 4);
  const path = join(d.rootDir, "bills.csv");
  const args = ["records", "export", "--csv", "--issuer", "cloud tasks", "--out", path];
  const plan = await d.cli(...args, "--dry-run");
  assert.equal(plan.rows, 4);
  assert.equal(plan.csv, undefined);
  await assert.rejects(stat(path), { code: "ENOENT" });
  await d.text(...args);
  const lines = (await readFile(path, "utf8")).trimEnd().split("\n");
  assert.equal(lines.length, 5);
  assert.match(lines[1], /,receipt,Cloud Tasks,Receipt,8.50,GBP,CT-8403,/);
  const initial = await get();
  await d.cli("records", "dismiss", id, "--dry-run");
  assert.equal((await list()).ledger.matching, 4);
  await d.cli("records", "dismiss", id);
  assert.equal((await list()).ledger.matching, 3);
  const preview = await d.cli("records", "file", initial.message_id, "--dry-run");
  assert.equal(preview.records[0].dismissed, false);
  assert.equal((await get()).dismissed, true);
  await d.cli("records", "dismiss", id, "--restore");
  assert.equal((await get()).message_id, initial.message_id);
});

test("Recurring receipts keep a price increase, ignore payment warnings and stop on a cancellation", async t => {
  const { d, sync, add, issued } = await receipts(t);
  const subscriptions = () => d.cli("records", "subscriptions");
  const initial = await subscriptions();
  const plan = initial.subscriptions.find(s => s.issuer === "Cloud Tasks");
  assert.equal(plan.charge_count, 4);
  assert.equal(plan.cadence, "monthly");
  assert.equal(plan.yearly_cost.minor, 10200);
  assert.equal(plan.price_changes.length, 1);
  assert.deepEqual([plan.price_changes[0].from.minor, plan.price_changes[0].to.minor], [750, 850]);
  await add("late", issued(0), "Your subscription will be cancelled unless you pay", "Please update billing.");
  await sync();
  const current = async () => (await subscriptions()).subscriptions.find(s => s.id === plan.id);
  assert.equal((await current()).status, "active");
  await add("ended", issued(0), "Subscription ended", "We received your cancellation.");
  await sync();
  assert.equal((await current()).status, "ended");
});

test("Finishing a bill records the day it was paid, reopening restores the date on the receipt", async t => {
  const { d, list } = await receipts(t);
  const record = (await list()).ledger.records.at(-1);
  const { change } = await d.request("CreateTodo", {
    message_id: record.message_id, kind: "bill", title: "Pay Cloud Tasks", dry_run: false,
  });
  const task = change.changed[0];
  const transition = (action, dry_run = false) => d.request("SetTodoState", { todo_ids: [task.id], action, dry_run });
  const get = async () => (await d.request("GetRecord", { record_id: record.id })).record;
  const date = c => c.fields.find(f => f.field === "issued_at");
  assert.equal(date(record).source, "rule");
  await transition("done", true);
  assert.equal(date(await get()).source, "rule");
  await transition("done");
  const paid = await get();
  assert.equal(date(paid).source, "todo");
  assert.equal(date(paid).checked, true);
  assert.equal(paid.reference, record.reference);
  await transition("undo", true);
  assert.equal(date(await get()).source, "todo");
  await transition("undo");
  assert.equal(date(await get()).source, "rule");
  assert.equal((await get()).date, record.date);
  assert.equal((await list()).ledger.matching, 4);
});


test("Annual receipts produce one review task and ticking it off creates no spurious contract", async t => {
  const d = await fixture();
  t.after(d.stop);
  const account_id = d.status.sync_statuses[0].account_id;
  const expected = new Date(Date.now() + 8 * 86400000);
  if (expected.getUTCMonth() === 1 && expected.getUTCDate() === 29) expected.setUTCDate(28);
  const year = expected.getUTCFullYear();
  for (const i of [1, 2]) {
    const date = new Date(Date.UTC(year - i, expected.getUTCMonth(), expected.getUTCDate(), 8));
    await writeFile(join(d.rootDir, "spool", "renew" + i + ".msg"), [
      "Labels: INBOX", "From: Lantern <billing@lantern.example>", "Subject: Your receipt #LT-200" + i,
      "Date: " + date.toISOString().replace(".000", ""), "", "Total paid: EUR 36.50",
    ].join("\n"));
  }
  await d.request("SyncNow", { account_id, background: false });
  const until = Date.now() + 60000;
  let tasks;
  for (;;) {
    const { todos } = await d.request("ListTodos", { account_id, state: "open", limit: 100 });
    tasks = todos.filter(t => t.kind === "renewal" && t.counterparty === "Lantern");
    if (tasks.length) break;
    if (Date.now() > until) throw Error("Yearly review task was not scheduled");
    await delay(500);
  }
  assert.equal(tasks.length, 1);
  assert.equal(tasks[0].title, "Review Lantern renewal");
  assert.equal(tasks[0].due_at.slice(0, 10), expected.toISOString().slice(0, 10));
  const { subscriptions, signals } = await d.cli("records", "subscriptions");
  const plan = subscriptions.find(s => s.issuer === "Lantern");
  assert.equal(plan.confirmed, false);
  assert.equal(plan.cadence, "yearly");
  assert(signals.some(s => s.kind === "renewal_approaching" && s.subscription_id === plan.id));
  await d.cli("todo", "done", tasks[0].id);
  assert.equal((await d.cli("records", "list", "--issuer", "Lantern")).matching, 2);
});
