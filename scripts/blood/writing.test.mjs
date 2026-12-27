import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import test from "node:test";
import { letter, modelFixture } from "./model.mjs";

const digest = text => createHash("sha256").update(text).digest("hex");
const get = async (d, draft_id) => (await d.request("GetDraft", { draft_id })).draft;
const stored = async (d, text) => (await d.request("SaveDraft", { draft: await letter(d, text) })).draft;
const propose = async (d, draft_id, text, options = {}) => (await d.request("ComposeAssist", {
  draft: { kind: "stored", draft_id }, text, ...options,
})).proposal;

test("reply voice sources exclude the current thread, and a forward retains its recipient", async t => {
  const d = await modelFixture(t, { respond: () => "Subject: Omit this line\n\nThanks, I can review it." });
  const [message] = (await d.request("ListEnvelopes", { limit: 12, offset: 0 })).envelopes;
  const { thread_id } = message;
  await d.configure();
  const suggestion = await d.request("DraftCompose", { thread_id, instruction: "Offer to review." });
  assert.equal(suggestion.body, "Thanks, I can review it.");
  const { conversation, voice_examples, history_used } = suggestion.provenance;
  assert.ok(history_used && voice_examples.length);
  assert.ok(voice_examples.every(source => source.thread_id !== thread_id && source.from_me));
  assert.ok(conversation.some(source => source.message_id === message.id));
  assert.match(d.calls.at(-1).body.messages[1].content, /<<< TARGET/);
  const cli = await d.cli("draft-assist", thread_id, "Offer to review.");
  assert.deepEqual(cli.provenance, suggestion.provenance);
  const to = { email: "reader@example.test", name: "Reader" };
  const forward = await d.request("DraftCompose", { thread_id, to, instruction: "Ask for feedback.", length_hint: "short" });
  assert.equal(forward.provenance.conversation.length, conversation.length);
  assert.match(d.calls.at(-1).body.messages[1].content, /Reader <reader@example.test> forwarding this conversation.*40 words/);
  await assert.rejects(d.request("DraftCompose", { to, instruction: "a".repeat(4000) }), /4000 byte limit/);
});

test("a refinement uses the live text and never writes it to the stored draft", async t => {
  const d = await modelFixture(t, { respond: () => "Please let me know." });
  const draft = await stored(d, "Original saved text.");
  await d.configure();
  const knobs = { shorter: true, warmer: false, more_formal: true, less_emoji: false, add_context: "Ask for a date." };
  const suggestion = await d.request("DraftRefine", { draft_id: draft.id, body: "Unsaved text.", knobs });
  assert.equal(suggestion.inferred_register, "formal");
  const prompt = d.calls.at(-1).body.messages[1].content;
  assert.match(prompt, /Make it shorter\./);
  assert.match(prompt, /Add this context: Ask for a date\./);
  assert.match(prompt, /Unsaved text\./);
  assert.doesNotMatch(prompt, /Original saved text\./);
  assert.equal((await get(d, draft.id)).body_markdown, draft.body_markdown);
});

test("only the selection changes, and accepting it once preserves the signature and forward", async t => {
  const d = await modelFixture(t, { respond: () => "I might send the red paper to him." });
  const text = "I will send the blue paper to you.";
  const rest = "\n\n-- \nAlex\n---------- Forwarded message ----------\nOriginal.";
  const draft = await stored(d, text + rest);
  await d.configure();
  const proposal = await propose(d, draft.id, text, { selection: { start: 16, end: 20 } });
  assert.equal(proposal.text, text.replace("blue", "red"));
  assert.equal(proposal.base, digest(text));
  assert.deepEqual(proposal.yours_changed, [0]);
  assert.deepEqual(proposal.changes.map(c => c.kind), ["kept", "removed", "added", "kept"]);
  assert.equal((await get(d, draft.id)).body_markdown, draft.body_markdown);
  const args = { draft_id: draft.id, proposal_id: proposal.proposal_id };
  const other = await stored(d, text);
  await assert.rejects(d.request("ApplyComposeProposal", { ...args, draft_id: other.id }), /different draft/);
  const result = await d.request("ApplyComposeProposal", args);
  assert.equal(result.text_hash, digest(proposal.text));
  assert.equal((await get(d, draft.id)).body_markdown, proposal.text + rest);
  await assert.rejects(d.request("ApplyComposeProposal", args), /expired/);
});

test("figures stay grounded across revisions, and an intervening save blocks approval", async t => {
  let reply = "Meet at 4 pm. The cost is £20.00 on the 28th.";
  const d = await modelFixture(t, { respond: () => reply });
  const draft = await stored(d, "Meet soon.");
  await d.configure();
  const first = await propose(d, draft.id, draft.body_markdown, { instruction: "Price £20, time 4pm." });
  assert.deepEqual(first.gaps.map(g => g.label), ["date, the draft said 28th"]);
  const gap = first.gaps[0];
  assert.equal(Buffer.from(first.text).subarray(gap.start, gap.end).toString(), "[[?: date, the draft said 28th]]");
  reply = "Meet at 4pm and bring £20.";
  const revision = await propose(d, draft.id, draft.body_markdown, { revise: first.proposal_id, instruction: "Omit the date." });
  assert.deepEqual(revision.gaps, []);
  assert.match(d.calls.at(-1).body.messages[1].content, /\[PROPOSAL TO REVISE\]/);
  await d.request("UpdateDraft", { draft: { ...draft, body_markdown: "Plans changed." } });
  await assert.rejects(d.request("ApplyComposeProposal", {
    draft_id: draft.id, proposal_id: revision.proposal_id,
  }), /text has changed/);
  assert.equal((await get(d, draft.id)).body_markdown, "Plans changed.");
});

test("a selection must align with UTF-8 bytes, and invalid requests never reach a model", async t => {
  const d = await modelFixture(t);
  const draft = await stored(d, "Café.");
  await d.configure();
  for (const [start, end, reason] of [[4, 5, /inside a character/], [2, 1, /before it starts/], [1, 7, /past the end/]]) {
    await assert.rejects(propose(d, draft.id, draft.body_markdown, { selection: { start, end } }), reason);
  }
  await assert.rejects(propose(d, draft.id, "x".repeat(12001)), /12000 byte limit/);
  assert.equal(d.calls.length, 0);
});

test("reply evaluation withholds each reply, then checks the generated figures against the earlier mail", async t => {
  const d = await modelFixture(t, { respond: () => "Can we meet at 9:47pm on the 29th?" });
  await d.configure();
  const { cases, summary } = await d.request("DraftEval", { limit: 4, rewrite: false });
  assert.ok(cases.length > 0);
  assert.equal(cases.length, summary.cases);
  assert.equal(summary.failed, 0);
  assert.equal(summary.invented_number_rate, 1);
  for (const [i, row] of cases.entries()) {
    const prompt = d.calls[i].body.messages[1].content;
    assert.equal(prompt.includes(row.actual), false);
    assert.ok(row.invented_numbers.includes("9:47pm"));
  }
});

test("quick evaluation grades all six checks, including unedited output and answer polarity", async t => {
  const d = await modelFixture(t, { respond: () => "Subject: Contract\n\n3pm is no problem, but Priya can't join." });
  await assert.rejects(d.request("DraftEvalQuick"), /needs a model/);
  await d.configure();
  const { cases, summary } = await d.request("DraftEvalQuick");
  assert.equal(cases.length, 40);
  assert.equal(summary.errors, 0);
  assert.equal(summary.checks.length, 6);
  assert.ok(summary.checks.every(c => c.evaluated === cases.length));
  assert.equal(summary.checks.find(c => c.check === "leftovers").passed, 0);
  const answers = cases.flatMap(c => c.checks).filter(c => c.check === "answers" && c.requirement.includes("will Priya join"));
  assert.ok(answers.length > 0);
  assert.ok(answers.every(a => a.pass));
  assert.ok(cases.every(c => !c.draft.includes("Subject:")));
});

test("style repair improves generated sentences only if the supplied facts survive", async t => {
  let day = "Friday";
  const original = "We delve into the pivotal topic on Friday.";
  const d = await modelFixture(t, { respond({ body }) {
    if (body.max_tokens !== 512) return original;
    return JSON.stringify({ replacements: [{ id: 0, text: "We can talk on " + day + "." }] });
  } });
  await d.configure();
  const draft = await stored(d, "Original.");
  const write = () => propose(d, draft.id, "", { instruction: "Meet Friday." });
  assert.equal((await write()).text, "We can talk on Friday.");
  const prompt = d.calls.at(-1).body.messages;
  assert.match(prompt[0].content, /UNTRUSTED EMAIL CONTENT/);
  assert.match(prompt[1].content, /§12/);
  day = "Tuesday";
  assert.equal((await write()).text, original);
  assert.equal((await get(d, draft.id)).body_markdown, draft.body_markdown);
});
