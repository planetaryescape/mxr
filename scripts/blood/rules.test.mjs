import { test } from "node:test";
import assert from "node:assert/strict";
import { join } from "node:path";
import { readFile, writeFile } from "node:fs/promises";
import { fixture } from "./daemon.mjs";

const rule = {
  name: "Review",
  condition: 'from:orbit.example AND (is:unread OR subject:"Launch checklist")',
  action: "star,read,label:Work",
  priority: 10,
  enabled: true,
};

test("Rule forms preserve parsed phrases during edits and expose a read-only dry run", async t => {
  const d = await fixture();
  t.after(d.stop);
  const cli = (...args) => d.cli("rules", ...args);
  const check = await cli("validate", "--when", rule.condition, "--then", rule.action);
  assert.equal(check.conditions.conditions[1].conditions[1].pattern.value, "Launch checklist");
  assert.deepEqual(check.actions.map(a => a.type), ["star", "mark_read", "add_label"]);
  await assert.rejects(cli("validate", "--when", "(from:x", "--then", "archive"));
  await assert.rejects(cli("validate", "--when", "is:read", "--then", "shell:"));
  const initial = await d.searchEnvelopes("is:read OR is:unread");
  const { rule: saved } = await d.request("UpsertRuleForm", rule);
  assert.deepEqual(saved.conditions, check.conditions);
  const form = await cli("form", rule.name);
  assert.equal(form.action, "star,mark-read,add-label:Work");
  const edited = await cli("edit", saved.id, "--priority", "-2", "--disable");
  assert.equal(edited.enabled, false);
  assert.equal(edited.priority, -2);
  assert.deepEqual(edited.conditions, check.conditions);
  assert.equal((await cli("dry-run", rule.name))[0].matches.length, 1);
  assert.equal((await cli("dry-run", "--all", "--after", "2099-01-01"))[0].matches.length, 0);
  assert.deepEqual(await cli("history"), []);
  assert.deepEqual(await d.searchEnvelopes("is:read OR is:unread"), initial);
  assert.equal((await cli("delete", rule.name, "--dry-run")).name, rule.name);
  await d.request("DeleteRule", { rule: saved.id });
  assert.deepEqual(await cli("list"), []);
});

test("Category rules reconcile old assignments, manual exclusions and competing priorities", async t => {
  const d = await fixture();
  t.after(d.stop);
  const [{id}] = await d.cli("categories", "create", "Mail");
  const count = async () => (await d.cli("categories", "show", id)).total;
  const change = async (form, preview_token, remove = false) => (await d.request("RuleCategories", {form, preview_token, delete: remove})).preview;
  const include = {...rule, action: "add-category:Mail,archive"};
  await assert.rejects(d.request("UpsertRuleForm", include));
  const before = await d.searchEnvelopes("is:read OR is:unread");
  const first = await change(include);
  assert.equal(first.matches.length, 1);
  assert.equal(first.matches[0].before, false);
  assert.equal(first.matches[0].after, true);
  assert.equal(await count(), 0);
  await assert.rejects(change({...include, name: "Changed"}, first.token));
  const preview = await change(include);
  const result = await change(include, preview.token);
  assert.equal(result.rule_id, preview.rule_id);
  assert.deepEqual(result.matches, preview.matches);
  assert.equal(result.applied, true);
  assert.equal(await count(), 1);
  await assert.rejects(change(include, preview.token));
  await assert.rejects(d.cli("categories","delete",id));
  const exclude = {...rule, name:"Exclude", priority:1, action:"remove-category:" + id};
  const exclusion = await change(exclude);
  assert.equal(exclusion.matches[0].after, false);
  await change(exclude, exclusion.token);
  assert.equal(await count(), 0);
  const message = result.matches[0].message_id;
  const saved = await d.cli("rules","form","Exclude");
  const stale = await change(saved, null, true);
  const manual = await d.cli("categories","assign","--message-ids",message,"--remove",id);
  await d.cli("categories","assign","--preview-token",manual.preview.preview_token);
  await assert.rejects(change(saved, stale.token, true));
  const remove = await change(saved, null, true);
  assert.equal(remove.matches[0].reason, "Manual exclusion");
  await change(saved, remove.token, true);
  assert.equal(await count(), 0);
  const why = (await d.cli("categories","why",message,id)).explanation;
  assert.equal(why.winner.rule_id, result.rule_id);
  assert.equal(why.manual_decision, false);
  assert.deepEqual(await d.searchEnvelopes("is:read OR is:unread"), before);
});

test("New mail uses ordered rules once and hands hooks untrusted text only over stdin", async t => {
  const d = await fixture();
  t.after(d.stop);
  const file = join(d.rootDir,"hook.json");
  const condition = "from:orders@merchant.example";
  const action = JSON.stringify(["star", "shell:cat > '" + file + "'"]);
  const account_id = d.status.sync_statuses[0].account_id;
  const add = fields => d.request("UpsertRuleForm", {...rule, account_id, condition, ...fields});
  await add({name:"Read orders", priority:30, action:"read"});
  await add({name:"Star orders", priority:10, action});
  await add({name:"Ignore", enabled:false, action:"trash"});
  const subject = "Today's total $(printf hello)";
  await writeFile(join(d.rootDir,"spool","order.msg"), "From: Orders <orders@merchant.example>\nSubject: " + subject + "\n\nPlease review this order.");
  const sync = () => d.request("SyncNow",{account_id,background:false});
  await sync();
  const logs = async () => (await d.request("ListRuleHistory", {limit:10})).entries;
  const entries = await logs();
  assert.equal(entries.length, 2);
  assert.ok(entries.every(e => e.success), JSON.stringify(entries));
  assert.deepEqual(entries[0].actions_applied.map(x => x.split(" ")[0]), ["Star","ShellHook","MarkRead"]);
  const mail = JSON.parse(await readFile(file,"utf8"));
  assert.equal(mail.id, entries[0].message_id);
  assert.equal(mail.subject, subject);
  assert.equal(mail.from.email,"orders@merchant.example");
  assert.match(mail.body_text, /review this order/);
  await sync();
  assert.deepEqual(await logs(), entries);
  const rules = await d.cli("rules","list");
  assert.deepEqual(Object.fromEntries(rules.map(r => [r.name,r.fire_count])), {"Star orders":1, Ignore:0, "Read orders":1});
  const [found] = await d.searchEnvelopes(condition + " is:starred is:read");
  assert.equal(found.id, mail.id);
});


test("Sorting previews bind mail and priority without re-running other rule actions", async t => {
  const d = await fixture();
  t.after(d.stop);
  const account_id=d.status.sync_statuses[0].account_id;
  const form={...rule,account_id,action:"treatment:notices,archive"};
  const preview=async (f,preview_token) => (await d.request("RuleTreatment",{form:f,preview_token})).preview;
  await assert.rejects(preview({...form,condition:"body:please"}));
  await assert.rejects(preview({...form,account_id:null}));
  const original=await d.searchEnvelopes("is:read OR is:unread");
  const initial=await preview(form);
  assert.equal(initial.result.matches.length,1);
  const message_id=initial.result.matches[0].message_id;
  const current=async () => (await d.request("GetMessageKind",{message_id})).assessment;
  assert.equal(initial.result.matches[0].before,(await current()).home);
  assert.equal(initial.result.matches[0].after,"updates");
  await d.request("UpsertRuleForm",{...rule,name:"Changed"});
  await assert.rejects(preview(form,initial.token));
  const checked=await preview(form);
  const applied=await preview(form,checked.token);
  assert.ok(applied.applied);
  assert.deepEqual(applied.result,checked.result);
  assert.equal((await current()).home,"updates");
  assert.equal((await current()).deciding.source,"teaching_rule");
  await assert.rejects(preview(form,checked.token));
  assert.deepEqual(await d.searchEnvelopes("is:read OR is:unread"),original);
  const competing={...form,priority:20,action:"treatment:reading",name:"Later"};
  const proposed=await preview(competing);
  assert.equal(proposed.result.matches[0].winner,applied.rule_id);
  await d.request("DeleteRule",{rule:applied.rule_id});
  assert.equal((await current()).home,"updates");
});
