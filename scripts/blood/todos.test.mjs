import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";
import test from "node:test";
import { writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fixture } from "./daemon.mjs";

const list = async (d, state = "open") => (await d.request("ListTodos", { state, limit: 200 })).todos;
const lookup = async (d, todo_id) => (await d.request("GetTodo", { todo_id })).todo;

test("manual tasks preview their source, edits, schedule and batch transitions", async t => {
  const d = await fixture();
  t.after(d.stop);
  const source = (await d.request("ListEnvelopes", { limit: 1, offset: 0 })).envelopes[0];
  const create = { message_id: source.id, title: "Pay  the invoice", kind: "bill", due: "tomorrow" };
  const { change: preview } = await d.request("CreateTodo", { ...create, dry_run: true });
  assert.equal(preview.changed[0].title, "Pay the invoice");
  assert.equal(preview.changed[0].source_message_id, source.id);
  assert(!(await list(d)).some(row => row.origin === "manual"));
  const { change } = await d.request("CreateTodo", { ...create, dry_run: false });
  const { id, due_at } = change.changed[0];
  assert.equal(due_at, preview.changed[0].due_at);
  const short = id.slice(5, 17);
  assert.equal((await lookup(d, short)).id, id);
  const edits = [{ field: "amount", value: "£59.95" }, { field: "who", value: "Supplier" }];
  const edit = dry_run => d.request("UpdateTodo", { todo_id: id, edits, dry_run });
  assert.equal((await edit(true)).change.changed[0].amount.minor, 5995);
  assert.equal((await lookup(d, id)).amount, undefined);
  await edit(false);
  assert.equal((await lookup(d, id)).counterparty, "Supplier");
  const schedule = dry_run => d.request("ScheduleTodo", { todo_id: id, when: "tomorrow 10am", dry_run });
  const scheduled = (await schedule(true)).change.changed[0].scheduled_for;
  assert.equal((await lookup(d, id)).scheduled_for, undefined);
  assert.equal((await schedule(false)).change.changed[0].scheduled_for, scheduled);
  const transition = (action, dry_run, todo_ids = [id, short]) => d.request("SetTodoState", { todo_ids, action, dry_run });
  await assert.rejects(transition("done", false, [id, "missing-task"]), /No to-do/);
  assert.equal((await transition("done", true)).change.changed.length, 1);
  assert.equal((await lookup(d, id)).state, "open");
  assert.equal((await transition("done", false)).change.changed[0].state, "done");
  assert.deepEqual((await transition("done", false)).change.unchanged, [id]);
  assert.equal((await transition("dismiss", false)).change.changed[0].state, "dismissed");
  assert.equal((await transition("undo", false)).change.changed[0].state, "open");
  assert.equal((await lookup(d, id)).amount.minor, 5995);
});

test("an open bill keeps the conversation in the inbox in a digest preview", async t => {
  const d = await fixture(110);
  t.after(d.stop);
  const { envelopes } = await d.request("ListEnvelopes", { offset: 0, limit: 100 });
  const thread_ids = [...new Set(envelopes.map(m => m.thread_id))];
  const deadline = Date.now() + 30000;
  let bill;
  do {
    await d.request("GetModeMembership", { thread_ids });
    bill = (await list(d)).find(row => row.title === "Pay water bill");
    if (!bill) await delay(150);
  } while (!bill && Date.now() < deadline);
  assert.ok(bill, "The water bill must appear after indexing");
  const { result } = await d.request("LetGoDigest", { dry_run: true });
  assert.equal(bill.amount.minor, 4820);
  assert.equal(bill.action.domain, "thameswater.co.uk");
  assert.equal(bill.action.trusted, false);
  assert.equal(result.in_todo_count, 3);
  const { threads } = await d.request("GetModeMembership", { thread_ids: [bill.thread_id, bill.thread_id] });
  assert.equal(threads.length, 1);
  const thread = threads[0];
  assert.deepEqual(thread.held_by, ["todo", "updates"]);
  assert.deepEqual(thread.modes[0].todo_ids, [bill.id]);
  const unit = thread.asks.flatMap(a => a.units).find(u => u.answer === "asks_you");
  assert.equal(unit.quote, bill.why);
  assert.equal(unit.amount.minor, bill.amount.minor);
  assert.equal(unit.due.at, bill.due_at);
  const run = dry_run => d.request("SetTodoCatchup", { decision: { decision: "keep", todo_ids: [bill.id] }, dry_run });
  assert.equal((await run(true)).change.changed[0].catchup, "kept");
  assert.equal((await lookup(d, bill.id)).catchup, "pending");
  assert.equal((await run(false)).change.changed[0].catchup, "kept");
  assert.deepEqual((await run(false)).change.unchanged, [bill.id]);
});


test("correction undo restores the previous task and rejects intervening edits", async t => {
  const d = await fixture();
  t.after(d.stop);
  const { envelopes } = await d.request("ListEnvelopes", { limit: 1, offset: 0 });
  const { change } = await d.request("CreateTodo", { message_id: envelopes[0].id, title: "Send totals", dry_run: false });
  const todo_id = change.changed[0].id;
  const edits = [{ field: "title", value: "Send invoice" }, { field: "due", value: "tomorrow" }];
  const correct = dry_run => d.request("CorrectTodo", { todo_id, reason: "wrong_details", edits, dry_run });
  const undo = (correction_id, dry_run) => d.request("UndoTodoCorrection", { todo_id, correction_id, dry_run });
  const preview = (await correct(true)).change;
  assert.equal(preview.correction_undo, undefined);
  assert.equal(preview.changed[0].title, "Send invoice");
  assert.equal((await lookup(d, todo_id)).title, "Send totals");
  const token = (await correct(false)).change.correction_undo;
  assert.ok(token);
  assert.equal((await undo(token, true)).change.changed[0].title, "Send totals");
  assert.ok((await lookup(d, todo_id)).due_at);
  await undo(token, false);
  const restored = await lookup(d, todo_id);
  assert.equal(restored.due_at, undefined);
  assert.equal(restored.title, "Send totals");
  await assert.rejects(undo(token, false), /no longer the latest/);
  const next = (await correct(false)).change.correction_undo;
  await d.request("UpdateTodo", { todo_id, edits: [{ field: "title", value: "Keep new title" }], dry_run: false });
  await assert.rejects(undo(next, false), /newer work was kept/);
  assert.equal((await lookup(d, todo_id)).title, "Keep new title");
});


test("the todo CLI and daemon share the same schedule, list and undo path", async t => {
  const d = await fixture();
  t.after(d.stop);
  const source = (await d.request("ListEnvelopes", { limit: 1, offset: 0 })).envelopes[0];
  const create = ["todo", "add", "--from", source.id, "--title", "Sign the contract", "--kind", "sign", "--due", "tomorrow"];
  const preview = await d.cli(...create, "--dry-run");
  assert.equal(preview.dry_run, true);
  const created = (await d.cli(...create)).changed[0];
  const { id } = created;
  assert.equal((await d.cli("todo", "why", id)).source_message_id, source.id);
  const rows = await d.cli("todo", "list", "--state", "open");
  assert(rows.some(row => row.id === id));
  assert.equal((await d.cli("todo", "edit", id, "title=Review the contract")).changed[0].title, "Review the contract");
  const runway = await d.cli("todo");
  assert(runway.now.some(row => row.id === id));
  await d.cli("todo", "snooze", id, "tomorrow", "at", "10am");
  assert.ok((await lookup(d, id)).scheduled_for);
  await d.cli("todo", "snooze", id, "--clear");
  assert.equal((await lookup(d, id)).scheduled_for, undefined);
  await d.cli("todo", "done", id);
  assert.equal((await lookup(d, id)).state, "done");
  await d.cli("todo", "undo", id);
  assert.equal((await lookup(d, id)).state, "open");
});


test("daemon titles are preserved and both CLI formats filter terminal controls", async t => {
  const d = await fixture();
  t.after(d.stop);
  const message_id = (await d.request("ListEnvelopes", { limit: 1, offset: 0 })).envelopes[0].id;
  const title = "Review \x1b[2J\u202e invoice";
  const { change } = await d.request("CreateTodo", { message_id, title, kind: "bill", dry_run: false });
  assert.equal(change.changed[0].title, title);
  assert((await d.cli("todo", "list", "--state", "open")).some(row => row.title === "Review  [2J invoice"));
  const rendered = await d.text("todo", "list", "--state", "open", "--format", "table");
  assert.match(rendered, /Review .* invoice/);
  assert.doesNotMatch(rendered, /[\u001b\u202e]/);
});

test("payment link warnings and explicit references come from the source message", async t => {
  const d = await fixture();
  t.after(d.stop);
  const account_id = d.status.sync_statuses[0].account_id;
  await writeFile(join(d.rootDir, "spool", "invoice.msg"), [
    "From: Accounts <billing@supplier.example>",
    "Subject: Quarterly invoice and report",
    "Labels: INBOX, UNREAD", "",
    "Invoice number: OLD22123", "Payment Reference: TEST-1234",
    "Amount due: GBP 122.25", "Pay now: https://invoice.stripe.com/i/example",
    "Pay online: http://supplier.example/pay",
  ].join("\n"));
  await d.request("SyncNow", { account_id, background: false });
  const { envelopes } = await d.request("ListEnvelopes", { account_id, limit: 50, offset: 0 });
  const m = envelopes.find(item => item.subject === "Quarterly invoice and report");
  assert.ok(m);
  const create = await d.request("CreateTodo", { message_id: m.id, kind: "bill", title: "Confirm invoice", dry_run: false });
  const todo_id = create.change.changed[0].id;
  const { details } = await d.request("GetTodoPaymentDetails", { todo_id });
  assert.equal(details.sender, "Accounts <billing@supplier.example>");
  assert.equal(details.has_conflicts, false);
  assert.deepEqual(details.fields.map(f => f.value), ["£122.25", "TEST-1234", "https://invoice.stripe.com/i/example"]);
  assert.equal(details.fields[2].verified, false);
  assert(details.warnings.some(w => w.includes("hosted provider invoice.stripe.com")));
  assert(details.warnings.some(w => w.includes("insecure HTTP")));
  assert.deepEqual(await d.cli("todo", "payment-details", todo_id), details);
});
