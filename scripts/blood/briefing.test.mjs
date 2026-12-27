import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { setTimeout as delay } from "node:timers/promises";
import test from "node:test";
import { modelFixture } from "./model.mjs";

const first = async d => (await d.request("ListEnvelopes", { limit: 12, offset: 0 })).envelopes[0];
const batch = async (d, thread_ids, generate = false) => (await d.request("GetThreadGists", {
  thread_ids, generate, automated: false,
})).batch;

test("a batch returns while the model is busy and does not queue the same conversation twice", async t => {
  let release;
  const waiting = new Promise(resolve => { release = resolve; });
  const d = await modelFixture(t, { async respond() {
    await waiting;
    return JSON.stringify({ gist: "The team is discussing a launch checklist." });
  } });
  const { thread_id } = await first(d);
  assert.equal((await batch(d, [thread_id])).model, "disabled");
  await d.configure({ request_timeout_secs: 12 });
  const missing = randomUUID();
  const preview = await batch(d, [thread_id, missing, thread_id]);
  assert.deepEqual(preview.skipped, [
    { thread_id: missing, reason: "not_found" }, { thread_id, reason: "not_generated" },
  ]);
  assert.deepEqual((await batch(d, [thread_id, thread_id], true)).queued, [thread_id]);
  try {
    for (let i = 0; !d.calls.length && i < 100; i++) await delay(40);
    assert.equal(d.calls.length, 1);
    assert.deepEqual((await batch(d, [thread_id], true)).in_flight, [thread_id]);
    assert.ok((await d.request("GetStatus")).total_messages);
  } finally {
    release();
  }
  let done;
  for (let i = 0; !done && i < 100; i++) {
    await delay(40);
    [done] = (await batch(d, [thread_id])).gists;
  }
  assert.equal(done?.status, "ready");
  assert.equal(done.from_cache, true);
  assert.equal(d.calls.length, 1);
});

test("an unsupported amount fails the gist and an unsupported quote leaves the summary intact", async t => {
  const id = randomUUID();
  let answer = { gist: "It will cost €9187." };
  const d = await modelFixture(t, { respond: () => JSON.stringify(answer) });
  const { thread_id } = await first(d);
  await d.configure();
  const read = async () => (await d.request("GetThreadGist", { thread_id, refresh: true })).gist;
  assert.equal((await read()).status, "failed");
  answer = { gist: "The team is planning.", ask: { summary: "Check the history.", msg_id: id, quote: "Wrong words here." } };
  assert.deepEqual((await read()).ask, { summary: "Check the history." });
  answer.ask.quote = "Do you remember why we dropped";
  const { ask } = await read();
  assert.equal(ask.quote.text, answer.ask.quote);
  assert.notEqual(ask.quote.message_id, id);
  assert.ok(d.calls.at(-1).body.messages[1].content.includes(ask.quote.message_id));
});

test("a briefing cites only the requested thread and refresh bypasses its cache", async t => {
  const d = await modelFixture(t, { respond({ body }) {
    const [, msg_id] = body.messages[1].content.match(/\[msg_id=([^\]]+)\]/);
    return JSON.stringify({ summary: "The launch is under review.", citations: [
      { msg_id, quote: "Launch" }, { msg_id: randomUUID(), quote: "Unrelated mail" },
    ] });
  } });
  const { thread_id } = await first(d);
  const read = async refresh => (await d.request("GetThreadBriefing", { thread_id, refresh })).briefing;
  assert.match((await read(false)).body_markdown, /disabled/);
  await d.configure();
  const result = await read(false);
  assert.equal(result.citations.length, 1);
  assert.equal(result.citations[0].thread_id, thread_id);
  assert.equal((await read(false)).from_cache, true);
  assert.equal((await read(true)).from_cache, false);
  assert.equal(d.calls.length, 2);
});

test("archive answers require evidence from the retrieved mail unless the model declines to answer", async t => {
  let response;
  let source;
  const d = await modelFixture(t, { respond({ body }) {
    source = body.messages[1].content.match(/\[msg_id=([^\]]+)\]/)[1];
    return response ?? JSON.stringify({ answer: "Launch", citations: [{ msg_id: source, quote: "Launch" }] });
  } });
  const { account_id } = await first(d);
  const read = async () => (await d.request("ArchiveAsk", {
    question: "Launch checklist", filters: { account_id, mode: "lexical" }, limit: 3,
  })).answer;
  assert.ok((await read()).citations.length > 0);
  await d.configure();
  const answer = await read();
  assert.equal(answer.citations[0].message_id, source);
  assert.equal(answer.text, "Launch");
  response = JSON.stringify({ answer: "Not enough evidence" });
  assert.deepEqual((await read()).citations, []);
  response = JSON.stringify({ answer: "Launch", citations: [{ msg_id: randomUUID(), quote: "Launch" }] });
  await assert.rejects(read(), /cited unknown msg_id/);
  response = JSON.stringify({ answer: "Launch" });
  await assert.rejects(read(), /requires at least one citation/);
  response = "not JSON";
  await assert.rejects(read(), /JSON/);
});
