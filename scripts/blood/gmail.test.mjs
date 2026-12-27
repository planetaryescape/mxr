import assert from "node:assert/strict";
import { test } from "node:test";
import { gmailAccount, testProvider } from "./oauth.mjs";

function message(id, labels = ["INBOX", "UNREAD", "Label_5"]) {
  const mime = [
    "From: Reader <reader@example.test>",
    "To: testgmail@example.test",
    "Date: Tue, 7 Apr 2026 12:34:56 +0000",
    "Subject: Project report " + id,
    "Message-ID: <" + id + "@example.test>",
    "Content-Type: text/plain; charset=utf-8",
    "", "Report body for " + id, "",
  ].join("\r\n");
  return { id, threadId: "conversation", labelIds: labels, raw: Buffer.from(mime).toString("base64url") };
}

const labels = [
  { id: "INBOX", name: "INBOX", type: "system" },
  { id: "SENT", name: "SENT", type: "system" },
  { id: "STARRED", name: "STARRED", type: "system" },
  { id: "TRASH", name: "TRASH", type: "system" },
  { id: "DRAFT", name: "DRAFT", type: "system" },
  { id: "Label_5", name: "Reports", type: "user", color: { backgroundColor: "#ffffff" } },
];

async function mailbox(t, handler) {
  const account = gmailAccount();
  const d = await testProvider(t, (r, all) => {
    if (r.url.pathname === "/token") return [200, { access_token: "local-token", expires_in: 3600 }];
    if (r.headers.authorization !== "Bearer local-token") return [401, {}];
    const route = r.url.pathname.replace("/gmail/v1/users/me/", "");
    const planned = handler(route, r, all);
    if (planned) return planned;
    if (route === "profile") return [200, { historyId: "100", emailAddress: account.email }];
    if (route === "labels") return [200, { labels }];
    if (route === "messages") return [200, { messages: [{ id: "a" }] }];
    if (route === "history") return [200, { historyId: "100" }];
    if (route.startsWith("messages/") && r.method === "GET") return [200, message(route.split("/")[1])];
    return [404, {}];
  });
  const auth = await d.start(account);
  const result = await d.finish(auth, true);
  assert.equal(result.state, "authorized", result.error);
  const sync = () => d.request("SyncNow", { account_id: account.key });
  const search = () => d.searchEnvelopes("report", "--account", account.key);
  const cli = (...args) => d.cli(...args, "--account", account.key);
  await sync();
  return { ...d, sync, search, cli };
}

test("Gmail handles paged full sync, history, expired cursors and a failed page without losing mail", async t => {
  let step = "initial";
  const d = await mailbox(t, (route, r) => {
    if (route === "messages") {
      if (step === "recover") return [200, { messages: [{ id: "d" }] }];
      if (r.url.searchParams.has("pageToken")) return [200, { messages: [{ id: "b" }] }];
      return [200, { messages: [{ id: "a" }], nextPageToken: "next+" }];
    }
    if (route === "history" && step === "delta") {
      return [200, { historyId: "150", history: [
        { messagesDeleted: [{ message: { id: "a" } }] },
        { labelsRemoved: [{ message: { id: "b" }, labelIds: ["UNREAD"] }] },
        { messagesAdded: [{ message: { id: "c" } }], messages: [{ id: "c" }] },
      ] }];
    }
    if (route === "history" && step === "broken") return [200, { historyId: "180", history: [{ messages: [{ id: "d" }] }] }];
    if (route === "history" && step === "loop") return [200, { historyId: "180", nextPageToken: "repeat" }];
    if (route === "history" && step === "recover") return [404, { error: { code: 404 } }];
    if (route === "messages/b" && step === "delta") return [200, message("b", ["STARRED"])];
    if (route === "messages/d" && step === "broken") return [503, {}];
  });
  const first = await d.search();
  assert.equal(first.length, 2);
  assert.equal(first[0].thread_id, first[1].thread_id);
  assert.ok(d.requests.some(r => r.url.searchParams.get("pageToken") === "next+"));
  const tag = (await d.cli("labels")).find(l => l.name === "Reports");
  assert.equal(tag.provider_id, "Label_5");
  assert.equal(tag.total_count, 2);
  step = "delta";
  await d.sync();
  const subjects = async () => (await d.search()).map(m => m.subject).sort();
  assert.deepEqual(await subjects(), ["Project report b", "Project report c"]);
  assert.equal(d.requests.filter(r => r.url.pathname.endsWith("/messages/c")).length, 1);
  assert.equal((await d.searchEnvelopes("is:starred", "--account", "testgmail")).length, 1);
  step = "broken";
  await assert.rejects(d.sync(), /503/);
  assert.deepEqual(await subjects(), ["Project report b", "Project report c"]);
  step = "loop";
  await assert.rejects(d.sync(), /repeated/);
  step = "recover";
  await d.sync();
  const history = d.requests.filter(r => r.url.pathname.endsWith("/history"));
  assert.equal(history.at(-1).url.searchParams.get("startHistoryId"), "150");
  assert.deepEqual(await subjects(), ["Project report d"]);
});

test("Gmail mutations preserve the rest of the labels and sending keeps the remote id", async t => {
  const labels = new Set(["INBOX", "UNREAD", "Label_5"]);
  const d = await mailbox(t, (route, r) => {
    if (route === "messages/a/modify") {
      const edit = JSON.parse(r.raw);
      for (const label of edit.addLabelIds) labels.add(label);
      for (const label of edit.removeLabelIds) labels.delete(label);
      return [200, { id: "a" }];
    }
    if (route === "messages/a") return [200, message("a", [...labels])];
    if (route === "history") return [200, { historyId: "200", history: [{ messages: [{ id: "a" }] }] }];
    if (route === "messages/send") return [200, { id: "sent-42", threadId: "sent-thread" }];
  });
  const [item] = await d.search();
  await d.cli("star", item.id, "--dry-run");
  assert.equal(d.requests.filter(r => r.url.pathname.endsWith("/modify")).length, 0);
  await d.request("SetFlags", { message_id: item.id, flags: "READ | STARRED" });
  assert.deepEqual([...labels].sort(), ["INBOX", "Label_5", "STARRED"]);
  await d.cli("archive", item.id, "--yes");
  assert.deepEqual([...labels].sort(), ["Label_5", "STARRED"]);
  const receipt = await d.cli("compose", "--to", "writer@example.test", "--bcc", "copy@example.test", "--subject", "Status", "--body", "Complete", "--yes");
  assert.equal(receipt.provider_message_id, "sent-42");
  const send = d.requests.find(r => r.url.pathname.endsWith("/messages/send"));
  const mime = Buffer.from(JSON.parse(send.raw).raw, "base64url").toString();
  assert.match(mime, /Bcc: copy@example\.test/);
  assert.match(mime, /Subject: Status/);
});

test("Gmail revisions prevent an unseen remote edit from being overwritten or sent", async t => {
  let remote;
  const d = await mailbox(t, (route, r) => {
    if (route === "drafts" && r.method === "POST") {
      remote = { id: "draft-one", message: { id: "r1", ...JSON.parse(r.raw).message } };
      return [200, remote];
    }
    if (route === "drafts/draft-one") {
      if (r.method === "DELETE") return [204, {}];
      if (r.method === "PUT") remote = { id: "draft-one", message: { id: "r4", ...JSON.parse(r.raw).message } };
      return [200, remote];
    }
  });
  const saved = await d.cli("compose", "--to", "reader@example.test", "--subject", "Local subject", "--body", "Draft body", "--draft");
  const draft_id = saved.draft_id;
  const local = (await d.request("GetDraft", { draft_id })).draft;
  const push = () => d.request("RetryDraftSync", { draft_id });
  const status = () => d.request("GetDraftSyncStatus", { draft_id });
  assert.equal((await push()).status.provider_draft_revision, "r1");
  remote.message = message("r2");
  await assert.rejects(push(), /remote draft changed/);
  const conflict = (await status()).status;
  assert.equal(conflict.state, "conflicted");
  assert.equal(conflict.conflict.subject, "Project report r2");
  assert.equal(d.requests.filter(r => r.method === "PUT").length, 0);
  const choose = (resolution, expected_revision, dry_run) => d.request("ResolveDraftConflict", { draft_id, expected_revision, resolution, dry_run });
  const preview = await choose("keep_remote", local.revision, true);
  assert.equal(preview.draft.subject, "Project report r2");
  assert.equal((await d.request("GetDraft", { draft_id })).draft.subject, "Local subject");
  const picked = await choose("keep_remote", local.revision, false);
  assert.equal(picked.draft.subject, preview.draft.subject);
  assert.equal((await status()).status.state, "synced");
  remote.message = message("r3");
  await assert.rejects(push(), /remote draft changed/);
  const kept = await choose("keep_local", picked.draft.revision, false);
  assert.equal(kept.status.provider_draft_revision, "r4");
  assert.equal(d.requests.filter(r => r.method === "PUT").length, 1);
  assert.match(Buffer.from(remote.message.raw, "base64url").toString(), /Project report r2/);
  await d.request("DeleteDraft", { draft_id, expected_revision: picked.draft.revision });
  assert.equal(d.requests.filter(r => r.method === "DELETE").length, 1);
});


function invoicePdf(extra = []) {
  const lines = [...extra, "Account Number: 12345678", "Sort Code: 22-33-44"];
  const stream = "BT /F1 11 Tf 72 720 Td (" + lines.join(") Tj 0 -18 Td (") + ") Tj ET\n";
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>",
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    "<< /Length " + stream.length + " >>\nstream\n" + stream + "endstream",
  ];
  let pdf = "%PDF-1.4\n";
  const offsets = objects.map((object, i) => {
    const offset = String(pdf.length).padStart(10, "0");
    pdf += (i + 1) + " 0 obj\n" + object + "\nendobj\n";
    return offset + " 00000 n \n";
  });
  const index = pdf.length;
  pdf += "xref\n0 6\n0000000000 65535 f \n" + offsets.join("") + "trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n" + index + "\n%%EOF\n";
  return Buffer.from(pdf).toString("base64");
}

test("payment details report conflicts between a MIME body and a PDF and preserve page provenance", async t => {
  const raw = Buffer.from([
    "From: Billing <payments@vendor.example>", "To: testgmail@example.test",
    "Date: Tue, 7 Apr 2026 12:34:56 +0000", "Subject: Report for April",
    "Message-ID: <bill@example.test>", "MIME-Version: 1.0",
    'Content-Type: multipart/mixed; boundary="invoice"', "",
    "--invoice", "Content-Type: text/plain", "", "Account number: 87654321", "Our bank details have changed.",
    "--invoice", "Content-Type: application/pdf", 'Content-Disposition: attachment; filename="april.pdf"',
    "Content-Transfer-Encoding: base64", "", invoicePdf(),
    "--invoice", "Content-Type: text/plain", 'Content-Disposition: attachment; filename="payment.txt"',
    "", "Payment reference: APR-2134", "--invoice--", "",
  ].join("\r\n")).toString("base64url");
  const d = await mailbox(t, route => route === "messages/a" && [200, { ...message("a"), raw }]);
  const [letter] = await d.search();
  const title = "Check April report";
  const create = await d.request("CreateTodo", { message_id: letter.id, title, kind: "bill", dry_run: false });
  const todo_id = create.change.changed[0].id;
  const { details } = await d.request("GetTodoPaymentDetails", { todo_id });
  assert.deepEqual(details.sources_checked.map(s => s.status), ["checked", "checked", "checked"], JSON.stringify(details.warnings));
  assert(details.has_conflicts);
  assert(details.warnings.some(w => w.includes("changed bank details")));
  assert(details.warnings.some(w => w.includes("Conflicting account number")));
  const accounts = details.fields.filter(f => f.kind === "account_number");
  assert.deepEqual(accounts.map(f => f.value), ["87654321", "12345678"]);
  assert(accounts.every(f => !f.verified));
  assert.equal(accounts[1].page, 1);
  assert.equal(accounts[1].source_label, "april.pdf · page 1");
  assert(!details.fields.find(f => f.kind === "sort_code").verified);
  assert.equal(details.fields.find(f => f.kind === "reference").attachment_index, 2);
  assert.deepEqual(await d.cli("todo", "payment-details", todo_id), details);
  const display = await d.text("todo", "payment-details", todo_id, "--format", "table");
  assert.match(display, /NOTICE: Check every detail/);
  assert.match(display, /12345678  \[confirm\]\n    Source: april.pdf · page 1/);
  assert.match(display, /WARNING: Conflicting account number/);
});

test("an invoice PDF supplies the bill total, due date and transfer evidence to a sparse message", async t => {
  const raw = Buffer.from([
    "From: Billing <payments@vendor.example>", "To: testgmail@example.test",
    "Date: Wed, 4 Dec 2030 12:34:56 +0000", "Subject: Monthly account report",
    "Message-ID: <monthly@example.test>", "MIME-Version: 1.0",
    'Content-Type: multipart/mixed; boundary="bill"', "",
    "--bill", "Content-Type: text/plain", "", "Hi Alex, please see attached.",
    "--bill", "Content-Type: application/pdf", 'Content-Disposition: attachment; filename="invoice.pdf"',
    "Content-Transfer-Encoding: base64", "", invoicePdf(["Invoice INV-231", "Total payable: USD 145.00", "Pay by 19 December 2030", "Payment details:"]),
    "--bill--", "",
  ].join("\r\n")).toString("base64url");
  const d = await mailbox(t, route => route === "messages/a" && [200, { ...message("a"), raw }]);
  const [letter] = await d.search();
  const { todos } = await d.request("ListTodos", { state: "open", limit: 200 });
  const bill = todos.find(row => row.source_message_id === letter.id);
  assert.ok(bill, JSON.stringify(todos));
  assert.equal(bill.kind, "bill");
  assert.equal(bill.amount.minor, 14500);
  assert.equal(bill.amount.currency, "USD");
  assert.match(bill.due_at, /^2030-12-19/);
  const field = key => bill.fields.find(row => row.field === key);
  assert.equal(field("amount").source, "attachment");
  assert.equal(field("attachment").evidence, "invoice.pdf");
  assert.match(field("payment_details").evidence, /12345678/);
});
