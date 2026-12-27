import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash, randomUUID } from "node:crypto";
import { setTimeout as delay } from "node:timers/promises";
import { connect, fixture } from "./daemon.mjs";
import { mcp, profileFixture } from "./mcp.mjs";

const profile = [
  "[agents.profiles.mcp]",
  'safety_policy = "full"',
  'allowed_accounts = ["fake"]',
  "allow_destructive = true",
].join("\n");

async function session(t, settings = profile) {
  const daemon = settings ? await profileFixture(settings) : await fixture();
  const client = await mcp(daemon).catch(async error => {
    await daemon.stop();
    throw error;
  });
  t.after(async () => {
    try {
      await client.stop();
    } finally {
      await daemon.stop();
    }
  });
  async function call(name, args) {
    const response = await client.call(name, args);
    assert.equal(response.isError, false, name + " " + JSON.stringify(response).slice(0, 340));
    assert.deepEqual(JSON.parse(response.content[0].text), response.structuredContent);
    return response.structuredContent;
  }
  return { daemon, client, call };
}

test("stdio negotiation exposes structured schemas while the daemon checks the MCP profile", async t => {
  const { daemon, client } = await session(t, "");
  assert.equal(client.init.protocolVersion, "2025-06-18");
  assert.ok(client.init.capabilities.tools);
  assert.deepEqual((await client.request("ping")).result, {});
  const { tools } = (await client.request("tools/list")).result;
  assert.equal(new Set(tools.map(tool => tool.name)).size, 83);
  assert.ok(tools.every(tool => tool.name.startsWith("mxr_") && tool.inputSchema.type === "object"));
  assert.equal((await client.request("resources/list")).error.code, -32601);
  assert.equal((await client.call("mutate", { action: "bad", message_ids: [42] })).isError, true);
  assert.match((await client.call("status")).message, /agents\.profiles\.mcp/);
  await assert.rejects(connect(daemon.socketPath, "agent"), /agents\.profiles\.agent/);
});

test("account limits apply to status, searches, message lookups and a confirmed tool mutation", async t => {
  const { daemon, client, call } = await session(t, profile + '\n[accounts.second]\nname="Private"\nemail="private@example.test"\n[accounts.second.sync]\ntype="fake"');
  const accounts = (await daemon.request("ListAccounts")).accounts;
  const account_id = accounts.find(account => account.name === "Conformance Fake").account_id;
  const other = accounts.find(account => account.name === "Private").account_id;
  const status = await call("status");
  assert.deepEqual(status.accounts, ["Conformance Fake"]);
  assert.deepEqual(status.sync_statuses.map(x => x.account_id), [account_id]);
  for (const args of [{}, { account_id: other }]) {
    assert.match((await client.call("search", { ...args, query: "is:inbox" })).message, /account allowlist/);
    assert.match((await client.call("list_messages", args)).message, /account allowlist/);
  }
  const { results } = await call("search", { account_id, query: "is:inbox", limit: 3 });
  assert.ok(results.length && results.length <= 3);
  const row = results[0];
  const { envelope } = await call("read_message", { message_id: row.message_id });
  assert.equal(row.subject, envelope.subject);
  assert.deepEqual(row.from, envelope.from);
  const query = { action: row.flags.includes("STARRED") ? "unstar" : "star", message_ids: [row.message_id] };
  assert.equal((await call("mutate", query)).blocked, true);
  const preview = await call("mutation_preview", query);
  assert.equal(preview.dry_run, true);
  assert.deepEqual(preview.preview.envelopes.map(x => x.id), query.message_ids);
  const { result } = await call("mutate", { ...query, confirm: true });
  assert.equal(result.succeeded, 1);
  assert.ok(result.mutation_id);
  assert.notEqual((await call("read_message", { message_id: row.message_id })).envelope.flags, row.flags);
  assert.deepEqual((await call("sync")).results.map(result => result.account_id), [account_id]);
});

test("reply preparation keeps the workspace through save, review, edits and deletion", async t => {
  const { daemon, client, call } = await session(t);
  const [message] = await daemon.searchEnvelopes("is:unread");
  const reply = await call("prepare_reply", { message_id: message.id, body: "Review the changes", reply_all: true });
  const { draft, expected_workspace } = reply;
  assert.deepEqual(expected_workspace, daemon.workspace);
  assert.equal(draft.intent, "reply_all");
  assert.equal(draft.reply_headers.in_reply_to, reply.context.in_reply_to);
  assert.equal((await client.call("save_draft", { draft })).code, -32602);
  assert.match((await client.call("save_draft", { draft, expected_workspace: { ...expected_workspace, recovery_generation: randomUUID() } })).message, /workspace/i);
  const preview = await call("draft_preview", reply);
  assert.ok(preview.kind);
  await call("save_draft", reply);
  const draft_id = draft.id;
  const stored = await call("get_draft", { draft_id });
  assert.deepEqual(stored.expected_workspace, expected_workspace);
  assert.equal(stored.body_markdown, draft.body_markdown);
  const review = await call("delete_draft", { draft_id });
  assert.equal(review.dry_run, true);
  assert.equal(review.draft.revision, stored.revision);
  await call("update_draft", { draft: { ...stored, body_markdown: "Updated reply" } });
  const confirm = { draft_id, expected_workspace, expected_revision: stored.revision, confirm: true };
  assert.ok((await client.call("delete_draft", confirm)).code < 0);
  const edited = await call("get_draft", { draft_id, expected_workspace });
  assert.equal(edited.body_markdown, "Updated reply");
  assert.ok(edited.revision > stored.revision);
  const send = { ...confirm, operation_id: randomUUID(), expected_revision: edited.revision };
  assert.equal((await call("send_draft", { ...send, confirm: false })).blocked, true);
  assert.match((await client.call("send_draft", send)).message, /send gate/);
  await call("delete_draft", { ...confirm, expected_revision: edited.revision });
  assert.ok((await client.call("get_draft", { draft_id })).code < 0);
});

test("archive approval reuses its journal identity after reconnecting to the MCP server", async t => {
  const { daemon, client, call } = await session(t);
  const [message] = await daemon.searchEnvelopes("is:inbox");
  const { operation } = await call("archive_preview", { message_ids: [message.id] });
  assert.equal(operation.accepted, false);
  assert.equal(operation.items[0].message_id, message.id);
  const { operation_id } = operation.identity;
  assert.match((await client.call("archive_submit", { operation_id, confirm: false })).message, /confirmation/);
  await client.stop();
  const next = await mcp(daemon);
  try {
    const submit = await next.call("archive_submit", { operation_id, confirm: true });
    assert.deepEqual(submit.structuredContent?.operation.identity, operation.identity);
    let outcome;
    for (let i = 0; i < 100; i++) {
      outcome = (await next.call("archive_outcome", { operation_id })).structuredContent.operation;
      if (!outcome.running) break;
      await delay(50);
    }
    assert.equal(outcome.accepted, true);
    assert.equal(outcome.running, false);
    assert.deepEqual(outcome.identity, operation.identity);
    assert.ok(outcome.undo_available);
    assert.equal((await daemon.searchEnvelopes("is:inbox")).some(mail => mail.id === message.id), false);
  } finally {
    await next.stop();
  }
});

test("read-only profiles allow previews and reject execution even after client approval", async t => {
  const { daemon, client, call } = await session(t, profile.replace('"full"', '"read-only"'));
  const [message] = await daemon.searchEnvelopes("is:inbox");
  const args = { action: "trash", message_ids: [message.id] };
  assert.equal((await call("mutation_preview", args)).dry_run, true);
  assert.match((await client.call("mutate", { ...args, confirm: true })).message, /safety policy/);
  const envelope = (await call("read_message", { message_id: message.id })).envelope;
  assert.equal(envelope.flags, message.flags);
});

test("attachment tools check the byte count before a confirmed write and retain reviewed bytes", async t => {
  const { daemon, client, call } = await session(t);
  const [message] = await daemon.searchEnvelopes("is:unread");
  const reply = await call("prepare_reply", { message_id: message.id, body: "See report." });
  await call("save_draft", reply);
  const { draft, expected_workspace } = reply;
  const draft_id = draft.id;
  const account_id = draft.account_id;
  const resource_id = randomUUID();
  const bytes = Buffer.from([1, 0, 255, 250, 128, 31]);
  const metadata = { id: resource_id, draft_id, account_id, filename: "report.bin", mime_type: "application/octet-stream",
    length_bytes: bytes.length, sha256: createHash("sha256").update(bytes).digest("hex") };
  const input = { expected_workspace, metadata };
  const target = { resource_id, account_id, draft_id, expected_workspace };
  await call("draft_attachment_begin", input);
  await call("draft_attachment_begin", { ...input, confirm: true });
  const chunk = { ...target, offset: 0, data_base64: bytes.toString("base64") };
  assert.equal((await call("draft_attachment_chunk", chunk)).dry_run, true);
  for (const data_base64 of ["", "%", Buffer.alloc(65537).toString("base64")]) {
    assert.equal((await client.call("draft_attachment_chunk", { ...chunk, data_base64 })).code, -32602);
  }
  await call("draft_attachment_chunk", { ...chunk, confirm: true });
  assert.equal((await call("draft_attachment_finalize", target)).dry_run, true);
  await call("draft_attachment_finalize", { ...target, confirm: true });
  const stored = await call("get_draft", { draft_id });
  await call("update_draft", { draft: { ...stored, managed_attachments: [metadata] } });
  const updated = await call("get_draft", { draft_id });
  assert.equal(updated.managed_attachments[0].sha256, metadata.sha256);
});
