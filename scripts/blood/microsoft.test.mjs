import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import test from "node:test";
import { fixture } from "./daemon.mjs";

async function setup(t, fault = "") {
  const base = resolve("target-cli/blood-tests");
  await mkdir(base, { recursive: true });
  const dir = await mkdtemp(join(base, "microsoft-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const file = name => join(dir, name);
  await writeFile(file("fault"), fault);
  await writeFile(file("calls"), "");
  await writeFile(file("ms-todo"), "#!" + process.execPath + "\n" + await readFile(new URL("./task-peer.cjs", import.meta.url), "utf8"), { mode: 0o700 });
  const oldPath = process.env.PATH;
  let d;
  try {
    process.env.PATH = dir;
    d = await fixture();
  } finally {
    process.env.PATH = oldPath;
  }
  t.after(d.stop);
  const calls = async () => (await readFile(file("calls"), "utf8")).split("\n").filter(Boolean).map(x => JSON.parse(x));
  const remote = async () => JSON.parse(await readFile(file("peer"), "utf8"));
  const alter = async change => writeFile(file("peer"), JSON.stringify({ ...await remote(), ...change }));
  const select = key => writeFile(file("fault"), key);
  const source = (await d.request("ListEnvelopes", { limit: 1, offset: 0 })).envelopes[0];
  const create = await d.request("CreateTodo", { message_id: source.id, kind: "sign", title: "--today $(literal)", due: "tomorrow", dry_run: false });
  const todo_id = create.change.changed[0].id;
  const read = async () => (await d.request("GetTodo", { todo_id })).todo;
  const edit = value => d.request("UpdateTodo", { todo_id, edits: [{ field: "title", value }], dry_run: false });
  const link = async fingerprint => (await d.request("SendTodoToMicrosoft", { todo_id, dry_run: !fingerprint, fingerprint })).result;
  const sync = async dry_run => (await d.request("SyncMicrosoftTodos", { todo_id, dry_run })).sync.results[0];
  return { d, calls, read, edit, remote, alter, select, link, sync, todo_id };
}

test("task links require the exact reviewed fields and send context only via stdin", async t => {
  const { d, calls, link, edit, remote, todo_id } = await setup(t);
  assert((await d.request("GetMicrosoftTodoStatus")).status.installed);
  const preview = await link();
  assert.deepEqual(await calls(), []);
  assert.equal(preview.title, "--today $(literal)");
  const payload = { fields: { title: preview.title, due: preview.due, scheduled: null, completed: false }, notes: preview.notes };
  assert.equal(preview.fingerprint, createHash("sha256").update(JSON.stringify(payload)).digest("hex"));
  await edit("--now $(literal)");
  await assert.rejects(link(preview.fingerprint), /Preview this exact task again/);
  assert.deepEqual(await calls(), []);
  const reviewed = await link();
  const result = await link(reviewed.fingerprint);
  assert.equal(result.state, "linked", result.summary);
  assert.equal((await remote()).title, reviewed.title);
  assert.equal((await link(reviewed.fingerprint)).task_id, result.task_id);
  const adds = (await calls()).filter(c => c.args[1] === "add");
  assert.equal(adds.length, 1);
  assert.deepEqual(adds[0].args.slice(-2), ["--", "--now $(literal)"]);
  assert.equal(adds[0].stdin, reviewed.notes);
  assert(!adds[0].args.join(" ").includes("Source email ID"));
  assert(adds[0].args.some(a => a.endsWith(":" + todo_id)));
});

test("lost create replies cannot cause duplicate handoffs", async t => {
  const { link, calls, select, remote } = await setup(t, "lost-add");
  const preview = await link();
  assert.equal((await link(preview.fingerprint)).state, "unknown");
  await select("");
  assert.equal((await link(preview.fingerprint)).state, "unknown");
  assert.equal((await remote()).title, preview.title);
  assert.equal((await calls()).filter(c => c.args[1] === "add").length, 1);
});

test("independent edits merge after preview, conflicting titles pause and status flows both ways", async t => {
  const { d, link, calls, read, edit, sync, alter, remote, todo_id } = await setup(t);
  await link((await link()).fingerprint);
  await edit("File the agreement");
  await alter({ dueDateTime: { dateTime: "2028-02-29T00:00:00" } });
  const start = (await calls()).length;
  const preview = await sync(true);
  assert.equal(preview.state, "changes", preview.summary);
  assert.equal(preview.merged.due, "2028-02-29");
  assert.equal(preview.merged.title, "File the agreement");
  assert.deepEqual((await calls()).slice(start).map(c => c.args[1]), ["show"]);
  assert.equal((await sync(false)).state, "synced");
  assert.equal((await remote()).title, "File the agreement");
  assert.equal((await remote()).remoteTag, "independent");
  assert.equal((await sync(true)).state, "synced");
  await alter({ title: "Sign now" });
  await edit("Sign later");
  const conflict = await sync(false);
  assert.equal(conflict.state, "conflict");
  assert.equal(conflict.merged, null);
  assert.equal((await read()).title, "Sign later");
  assert.equal((await remote()).title, "Sign now");
  await alter({ title: "Sign later", status: "completed" });
  assert.equal((await sync(false)).state, "synced");
  assert.equal((await read()).state, "done");
  await d.request("SetTodoState", { todo_ids: [todo_id], action: "undo", dry_run: false });
  assert.equal((await sync(false)).state, "synced");
  assert.equal((await remote()).status, "notStarted");
  await alter({ recurrence: { pattern: "weekly" } });
  assert.equal((await sync(false)).state, "paused");
});

test("unconfirmed edits stay paused without replay until the same fields appear remotely", async t => {
  const { link, calls, edit, sync, alter, select } = await setup(t);
  await link((await link()).fingerprint);
  await edit("Send papers");
  await select("lost-edit");
  assert.equal((await sync(false)).state, "paused");
  await select("");
  assert.match((await sync(false)).summary, /unconfirmed/);
  assert.equal((await calls()).filter(c => c.args[1] === "edit").length, 1);
  await alter({ title: "Send papers" });
  assert.equal((await sync(false)).state, "synced");
});

test("CLI previews and fingerprints use the daemon task fields", async t => {
  const { d, calls, link, todo_id } = await setup(t);
  assert((await d.cli("todo", "microsoft", "status")).installed);
  const args = ["todos", "microsoft", "link", todo_id];
  const preview = await link();
  assert.deepEqual(await d.cli(...args, "--dry-run"), preview);
  assert((await d.text(...args, "--dry-run", "--format", "table")).includes("Fingerprint: " + preview.fingerprint));
  await assert.rejects(d.cli(...args));
  await assert.rejects(d.cli(...args, "--dry-run", "--fingerprint", preview.fingerprint));
  assert.deepEqual(await calls(), []);
  assert.equal((await d.cli(...args, "--fingerprint", preview.fingerprint)).state, "linked");
  assert.equal((await d.cli("todos", "microsoft", "sync", todo_id, "--dry-run")).results[0].todo_id, todo_id);
});

test("failed preflight or a refused creation leaves the task safe to retry", async t => {
  const { link, select, calls } = await setup(t);
  const { fingerprint } = await link();
  for (const fault of ["old", "huge", "refused"]) {
    await select(fault);
    await assert.rejects(link(fingerprint));
  }
  assert.equal((await calls()).filter(c => c.args[1] === "add").length, 1);
  await select("");
  assert.equal((await link(fingerprint)).state, "linked");
});

test("unexpected fields in a create reply keep the task unconfirmed", async t => {
  const { link, select, calls } = await setup(t, "mismatch");
  const { fingerprint } = await link();
  assert.equal((await link(fingerprint)).state, "unknown");
  await select("");
  assert.equal((await link(fingerprint)).state, "unknown");
  assert.equal((await calls()).filter(c => c.args[1] === "add").length, 1);
});

if (process.env.MXR_TEST_WORKERS === "1") test("automatic sync imports changes while the mailbox is idle", async t => {
  const { link, read, alter } = await setup(t);
  const { fingerprint } = await link();
  assert.equal((await link(fingerprint)).state, "linked");
  await alter({ title: "Remote edit" });
  const timeout = Date.now() + 75000;
  while (Date.now() < timeout) {
    if ((await read()).title === "Remote edit") return;
    await new Promise(resolve => setTimeout(resolve, 1000));
  }
  assert.fail("Automatic sync did not import the remote edit");
});
