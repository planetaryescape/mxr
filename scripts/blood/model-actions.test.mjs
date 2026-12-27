import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import test from "node:test";
import { letter, modelFixture } from "./model.mjs";

const snapshot = async d => (await d.request("ListEnvelopes", { limit: 50, offset: 0 })).envelopes;

test("a thread summary is reused by the daemon and CLI, and triage rejects malformed verdicts before caching", async t => {
  let malformed = true;
  const d = await modelFixture(t, { respond({ body }) {
    if (body.max_tokens !== 220) return "Send a proposal.";
    if (malformed) return "ACTION: no verdict";
    return "ACTION REQUIRED — Reply with a date.\n\nAnything else is outside the verdict.";
  } });
  const { thread_id } = (await snapshot(d))[0];
  await assert.rejects(d.request("SummarizeThread", { thread_id }), /disabled/);
  assert.equal(d.calls.length, 0);
  await d.configure();
  const response = await d.request("SummarizeThread", { thread_id });
  assert.equal(response.text, "Send a proposal.");
  assert.equal((await d.request("GetThread", { thread_id })).summary.text, response.text);
  assert.equal((await d.cli("summarize", thread_id)).summary, response.text);
  assert.equal(d.calls.filter(c => c.body.max_tokens === 700).length, 1);
  const request = { query: "is:unread", limit: 1, offset: 0 };
  await assert.rejects(d.request("TriageSearch", request), /did not start/);
  malformed = false;
  const first = await d.request("TriageSearch", request);
  assert.equal(first.llm_calls, 1);
  assert.equal(first.messages[0].cached, false);
  assert.equal(first.messages[0].verdict, "ACTION");
  assert.equal(first.messages[0].reason, "Reply with a date.");
  const second = await d.cli("triage", request.query, "--limit", "1", "--sort", "verdict");
  assert.equal(second.llm_calls, 0);
  assert.equal(second.messages[0].cached, true);
  assert.deepEqual(second, await d.cli("search", request.query, "--triage", "--limit", "1"));
  const hidden = await d.cli("triage", request.query, "--verdict", "routine");
  assert.equal(hidden.messages.length, 0);
  assert.equal(d.calls.filter(c => c.body.max_tokens === 220).length, 2);
});

test("promise detection verifies the model's words and the caller's time zone before displaying a deadline", async t => {
  const d = await modelFixture(t, { respond: () => JSON.stringify({ promises: [
    { what: "invented", due: "by Friday" }, { what: "Send the proposal!", due: "by Friday" },
    { what: "send the proposal", due: "Tuesday" },
  ] }) });
  const draft = await letter(d, "I'll send the\nproposal by Friday.");
  const detect = (text, time_zone = "America/New_York") => d.request("DetectPromises", {
    source: { kind: "draft", draft: { ...draft, body_markdown: text } },
    now: "2026-12-28T17:45:00Z", time_zone,
  });
  assert.equal((await detect(draft.body_markdown)).detection.status, "disabled");
  await d.configure({ model: "gpt-6-luna" });
  assert.equal((await detect(draft.body_markdown)).detection.status, "blocked");
  await d.configure();
  assert.equal((await detect("Thanks.\n\n> I'll send the proposal by Friday.")).detection.status, "ready");
  await assert.rejects(detect(draft.body_markdown, "Nowhere/Typo"), /Unknown time zone/);
  assert.equal(d.calls.length, 0);
  const { detection } = await detect(draft.body_markdown);
  assert.equal(detection.status, "ready");
  assert.equal(detection.promises.length, 1);
  assert.equal(detection.promises[0].what, "send the proposal");
  assert.equal(detection.promises[0].due_phrase, "by Friday");
  assert.equal(detection.promises[0].due.at, "2027-01-01T14:00:00Z");
  assert.deepEqual(detection.provenance.sources, ["your_message"]);
  const missing = await detect("I can send the proposal.");
  assert.equal(missing.detection.promises[0].due, undefined);
  assert.equal(missing.detection.promises[0].due_phrase, undefined);
});

test("a repeated send keeps one draft commitment and one independently detected promise", async t => {
  const d = await modelFixture(t, { respond: () => JSON.stringify({ commitments: [
    { what: "send the proposal", due: "Tuesday", direction: "yours" },
  ] }) });
  await d.configure();
  const data = await letter(d, "I will send the proposal.");
  const { draft } = await d.request("SaveDraft", { draft: data });
  const list = async () => (await d.request("ListCommitments", { account_id: draft.account_id, email: data.to[0].email })).commitments;
  for (let attempt = 0; attempt < 2; attempt++) {
    const { candidates } = await d.request("ExtractDraftCommitments", { draft });
    assert.equal(candidates.length, 1);
    assert.equal(candidates[0].what, "send the proposal");
    assert.equal(candidates[0].by_when, undefined);
  }
  const { send_identity, report } = await d.request("PreviewDraft", { draft, pending_attachments: [], context: {} });
  assert.equal(report.verdict, "safe");
  assert.equal((await list()).length, 0);
  const request = { draft_id: draft.id, send_identity, managed_attachments_reviewed: true };
  const result = await d.request("SendStoredDraft", request);
  assert.deepEqual(await d.request("SendStoredDraft", request), result);
  const commitments = await list();
  assert.deepEqual(commitments.map(row => row.what).sort(), ["I will send the proposal.", "send the proposal"]);
  assert.equal(commitments.filter(row => row.id.startsWith("ask_")).length, 1);
  assert.ok(commitments.every(row => row.status === "open" && row.evidence_msg_id === result.local_message_id));
});

test("decisions must cite real messages in the thread and keep the same id across repeated extraction", async t => {
  const d = await modelFixture(t, { respond: ({ body }) => {
    if (body.max_tokens !== 900) return "{}";
    const id = body.messages.at(-1).content.match(/\[msg_id=([^\]]+)\]/)[1];
    return JSON.stringify({ decisions: [
      { decision: "Send a new release", topic: "Release", rationale: "Fixes", evidence_msg_ids: [id] },
      { decision: "No citations" },
      { decision: "Foreign citation", evidence_msg_ids: [id, randomUUID()] },
    ] });
  } });
  await d.configure();
  const rebuild = () => d.cli("decisions", "rebuild", "--since", "30");
  assert.deepEqual(await rebuild(), { extracted: 1, skipped: 1, errors: 0 });
  const [decision] = await d.cli("decisions", "--topic", "RELEASE");
  assert.equal(decision.decision, "Send a new release");
  assert.match(decision.id, /^[0-9a-f]{64}$/);
  assert.equal(decision.evidence_msg_ids.length, 1);
  assert.deepEqual(await d.cli("decisions", "show", decision.id), decision);
  assert.equal((await d.request("GetDecision", { id: "missing" })).decision, null);
  assert.deepEqual(await rebuild(), { extracted: 1, skipped: 1, errors: 0 });
  assert.deepEqual((await d.cli("decisions")).map(row => row.id), [decision.id]);
});
