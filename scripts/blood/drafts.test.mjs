import assert from "node:assert/strict";
import { createHash, randomBytes, randomUUID } from "node:crypto";
import { readdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { test } from "node:test";
import { fixture } from "./daemon.mjs";

async function save(d, change = {}) {
  const [account] = await d.cli("accounts");
  const now = new Date().toISOString();
  const draft = {
    id: randomUUID(), account_id: account.id ?? account.account_id, to: [{ email: "reader@example.test" }], cc: [], bcc: [],
    subject: "Reviewed message", body_markdown: "A test note.", attachments: [], managed_attachments: [],
    created_at: now, updated_at: now, reply_headers: null, intent: "new", ...change,
  };
  return (await d.request("SaveDraft", { draft })).draft;
}

function upload(d, draft, bytes) {
  const metadata = {
    id: randomUUID(), draft_id: draft.id, account_id: draft.account_id, filename: "report.bin", mime_type: "application/octet-stream",
    length_bytes: bytes.length, sha256: createHash("sha256").update(bytes).digest("hex"),
  };
  const owner = { resource_id: metadata.id, account_id: metadata.account_id, draft_id: draft.id };
  const begin = () => d.request("BeginDraftAttachment", { metadata });
  const chunk = (offset, buf) => d.request("WriteDraftAttachmentChunk", { ...owner, offset, data_base64: buf.toString("base64") });
  const finish = () => d.request("FinalizeDraftAttachment", owner);
  return { metadata, begin, chunk, finish };
}

const spool = d => join(d.rootDir, "spool");
const receipts = async d => (await readdir(spool(d))).filter(x => x.startsWith("accepted-"));

test("managed attachments enforce owner, byte range, hash and revision at the draft boundary", async t => {
  const d = await fixture();
  t.after(d.stop);
  const draft = await save(d);
  const bytes = randomBytes(256 * 1024 + 29);
  const { metadata, begin, chunk, finish } = upload(d, draft, bytes);
  await d.request("PreviewDraftAttachment", { metadata });
  await assert.rejects(d.request("BeginDraftAttachment", { metadata: { ...metadata, filename: "../report" } }));
  await begin();
  await begin();
  await assert.rejects(d.request("BeginDraftAttachment", { metadata: { ...metadata, filename: "different" } }));
  await assert.rejects(chunk(1, bytes.subarray(0, 1)));
  await assert.rejects(chunk(0, bytes));
  await chunk(0, bytes.subarray(0, -29));
  await assert.rejects(finish());
  await chunk(bytes.length - 29, bytes.subarray(-29));
  await finish();
  await chunk(0, bytes.subarray(0, -29));
  await finish();
  await assert.rejects(chunk(0, Buffer.from("changed")), /conflict/);
  draft.managed_attachments = [metadata];
  const { draft: updated } = await d.request("UpdateDraft", { draft });
  assert.equal(updated.revision, draft.revision + 1);
  await assert.rejects(d.request("UpdateDraft", { draft }), /revision/);
  const oldWire = { ...updated };
  delete oldWire.managed_attachments;
  await assert.rejects(d.request("UpdateDraft", { draft: oldWire }), /upgrade/);
  await assert.rejects(d.request("CheckDraftSafety", { draft: oldWire, context: {} }), /upgrade/);
  const send = { draft_id: draft.id, send_identity: { operation_id: randomUUID(), expected_revision: updated.revision } };
  await assert.rejects(d.request("SendStoredDraft", send), /upgrade/);
  assert.deepEqual(await receipts(d), []);
  const request = { ...send, managed_attachments_reviewed: true };
  const receipt = await d.request("SendStoredDraft", request);
  assert.equal(receipt.kind, "SendReceipt");
  assert.deepEqual(await d.request("SendStoredDraft", request), receipt);
  const sent = await receipts(d);
  assert.equal(sent.length, 1);
  const witness = JSON.parse(await readFile(join(spool(d), sent[0]), "utf8"));
  assert.deepEqual(witness.attachments, [{ filename: metadata.filename, length_bytes: bytes.length, sha256: metadata.sha256 }]);
});

test("incomplete and corrupt resources cannot be attached, and draft content is unambiguous", async t => {
  const d = await fixture();
  t.after(d.stop);
  await assert.rejects(save(d, { body_html: "<p>Second</p>" }));
  const draft = await save(d, { body_markdown: undefined, body_html: "<p>Note</p>", body_text: "Note" });
  assert.equal(draft.body_text, "Note");
  assert.equal(draft.body_html, "<p>Note</p>");
  const resource = upload(d, draft, Buffer.from("original"));
  await resource.begin();
  await resource.chunk(0, Buffer.from("modified"));
  await assert.rejects(resource.finish(), /SHA-256/);
  await assert.rejects(d.request("UpdateDraft", { draft: { ...draft, managed_attachments: [resource.metadata] } }));
});

test("reviewed sends keep uncertain outcomes and reject retries that use a new identity", async t => {
  const d = await fixture();
  t.after(d.stop);
  const draft = await save(d);
  const { send_identity, report, requires_save } = await d.request("PreviewDraft", { draft, pending_attachments: [], context: {} });
  assert.equal(report.verdict, "safe");
  assert.equal(requires_save, false);
  await writeFile(join(spool(d), "send-uncertain"), "");
  const request = { draft_id: draft.id, send_identity };
  await assert.rejects(d.request("SendStoredDraft", request));
  const find = operation_id => d.request("GetSendOutcome", { account_id: draft.account_id, operation_id });
  const { outcome } = await find(send_identity.operation_id);
  assert.equal(outcome.state, "unknown");
  assert.deepEqual((await find("draft:" + draft.id)).outcome, outcome);
  await assert.rejects(d.request("SendStoredDraft", request), /unknown/);
  await assert.rejects(d.request("SendStoredDraft", { ...request, send_identity: { ...send_identity, operation_id: randomUUID() } }), /already owns/);
  await assert.rejects(d.request("UpdateDraft", { draft }));
  assert.equal((await receipts(d)).length, 1);
});

test("send review blocks placeholders even inside HTML and never reveals detected secrets", async t => {
  const d = await fixture();
  t.after(d.stop);
  const draft = await save(d, { body_markdown: undefined, body_html: "<p>&#91;[<b>?:</b> time]]</p>", body_text: "Meeting" });
  const check = async draft => (await d.request("CheckDraftSafety", { draft, context: {} })).report;
  const report = await check(draft);
  assert.equal(report.allowed, false);
  assert.equal(report.issues[0].code, "unfilled_gap");
  assert.equal(report.issues[0].override_token, null);
  const first = { operation_id: randomUUID(), expected_revision: 1 };
  await assert.rejects(d.request("SendStoredDraft", { draft_id: draft.id, send_identity: first }));
  const secret = "sk-" + "example".repeat(3);
  const other = await save(d, { body_markdown: "This is a test value " + secret });
  const blocked = await check(other);
  assert.equal(blocked.verdict, "blocked");
  assert.ok(!JSON.stringify(blocked).includes(secret));
  const token = blocked.issues[0].override_token;
  assert.ok(token);
  other.subject = "Changed";
  const { draft: edited } = await d.request("UpdateDraft", { draft: other });
  const second = { operation_id: randomUUID(), expected_revision: edited.revision };
  await assert.rejects(d.request("SendStoredDraft", { draft_id: edited.id, send_identity: second, override_safety_token: token }));
  const { issues } = await check({ ...edited, body_markdown: "Please see attached." });
  assert.equal(issues[0].code, "missing_attachment");
  assert.equal(issues[0].severity, "warning");
  assert.equal((await receipts(d)).length, 0);
});

test("replies reuse a draft in the thread and preserve manual recipients when the audience changes", async t => {
  const d = await fixture();
  t.after(d.stop);
  const [m] = await d.searchEnvelopes("is:inbox is:unread");
  const message_id = m.id;
  const { context } = await d.request("PrepareReply", { message_id, reply_all: true });
  const preview = await d.cli("drafts", "reply", message_id, "--all", "--dry-run");
  assert.equal(preview.from.email, context.from);
  assert.equal(preview.to.map(a => a.email).join(", "), context.reply_to);
  assert.equal(preview.cc.map(a => a.email).join(", "), context.cc);
  assert.equal((await d.cli("drafts")).length, 0);
  const draft = await d.cli("drafts", "reply", message_id, "--all");
  assert.equal(draft.reply_headers.in_reply_to, m.message_id_header);
  draft.body_markdown = "A personal reply.";
  draft.cc.push({ email: "manual@example.test" });
  draft.bcc.push({ email: context.reply_to });
  const { draft: current } = await d.request("UpdateDraft", { draft });
  const reuse = await d.cli("drafts", "reply", message_id, "--single");
  assert.equal(reuse.id, current.id);
  assert.equal(reuse.body_markdown, draft.body_markdown);
  const change = ["drafts", "audience", draft.id, "--expected-revision", String(current.revision), "--single"];
  const next = await d.cli(...change, "--dry-run");
  assert.equal(next.revision, current.revision);
  assert.equal(next.intent, "reply");
  const saved = await d.cli(...change);
  assert.equal(saved.revision, current.revision + 1);
  assert.deepEqual(saved.cc.map(x => x.email), ["manual@example.test"]);
  assert.equal(saved.bcc[0].email, context.reply_to);
  assert.equal(saved.to.length, 0);
  await assert.rejects(d.cli(...change), /revision/);
  const { context: forward } = await d.request("PrepareForward", { message_id });
  assert.ok(forward.source.content.body_html);
  assert.ok(forward.forwarded_content.includes(m.subject));
});

test("server drafts track the reviewed revision, reject stale changes and retire the link", async t => {
  const d = await fixture();
  t.after(d.stop);
  const draft = await save(d);
  const id = { draft_id: draft.id };
  const read = async () => (await d.request("GetDraftSyncStatus", id)).status;
  assert.equal((await read()).state, "local_only");
  assert.equal((await d.request("SaveDraft", { draft })).draft.revision, draft.revision);
  await assert.rejects(d.request("SaveDraft", { draft: { ...draft, subject: "Unreviewed" } }));
  await d.cli("drafts", "push", draft.id, "--dry-run");
  assert.equal((await read()).provider_draft_id, null);
  await d.request("SaveDraftToServer", { draft });
  const first = await read();
  assert.equal(first.state, "synced");
  assert.ok(first.provider_draft_id);
  assert.equal(first.synced_local_revision, draft.revision);
  const updated = (await d.request("UpdateDraft", { draft: { ...draft, subject: "Revision" } })).draft;
  await assert.rejects(d.request("SaveDraftToServer", { draft }));
  const second = (await d.request("RetryDraftSync", id)).status;
  assert.equal(second.provider_draft_id, first.provider_draft_id);
  assert.equal(second.synced_local_revision, updated.revision);
  await assert.rejects(d.request("ResolveDraftConflict", { ...id, resolution: "keep_remote" }));
  assert.deepEqual((await d.request("ListDraftSyncStatuses", { account_id: draft.account_id })).statuses, [second]);
  assert.deepEqual(await d.cli("drafts", "recover"), []);
  await d.request("DeleteDraft", { ...id, expected_revision: updated.revision });
  assert.deepEqual((await d.request("ListDraftSyncStatuses")).statuses, []);
  const other = { ...draft, id: randomUUID(), revision: undefined };
  assert.equal((await d.request("SaveDraftToServer", { draft: other })).draft.subject, draft.subject);
});


test("drafts attach previews all local files and checks revision before committing verified chunks", async t => {
  const d = await fixture();
  t.after(d.stop);
  const draft = await save(d);
  const bytes = randomBytes(524313);
  const path = join(d.rootDir, "file.bin");
  await writeFile(path, bytes);
  const attach = (...opts) => d.cli("drafts", "attach", draft.id, path, ...opts);
  const preview = await attach("--dry-run");
  assert.deepEqual(preview.attachments, [{ filename: "file.bin", length_bytes: bytes.length }]);
  await assert.rejects(attach("--expected-revision", "42"), /revision/);
  assert.deepEqual((await d.cli("drafts", "get", draft.id)).managed_attachments, []);
  const { draft: updated } = await attach("--expected-revision", String(preview.expected_revision));
  assert.equal(updated.revision, draft.revision + 1);
  assert.equal(updated.managed_attachments[0].sha256, createHash("sha256").update(bytes).digest("hex"));
  const review = await d.cli("send", draft.id, "--dry-run");
  assert.deepEqual(review.draft.managed_attachments, updated.managed_attachments);
});


test("draft requests reject absent, malformed and stale workspace identities before reading the draft", async t => {
  const d = await fixture();
  t.after(d.stop);
  const draft = await save(d);
  const read = owner => d.request("GetDraft", { draft_id: draft.id }, owner);
  await assert.rejects(read(null), { code: "workspace_owner_required" });
  await assert.rejects(read({ ...d.workspace, workspace_id: "invalid" }), { code: "workspace_owner_invalid" });
  await assert.rejects(read({ ...d.workspace, recovery_generation: randomUUID() }), { code: "workspace_conflict" });
  assert.equal((await read(d.workspace)).draft.id, draft.id);
});
