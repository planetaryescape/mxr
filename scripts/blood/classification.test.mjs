import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";
import test from "node:test";
import { fixture } from "./daemon.mjs";

test("classifier scores and mismatches survive each CLI format", async t => {
  const d = await fixture(110);
  t.after(d.stop);
  await d.request("GetDesk");
  await d.request("GetTodoRunway");
  await d.request("ListRecords", { filter: {}, limit: 50, offset: 0 });
  const end = Date.now() + 30000;
  let result;
  do {
    result = await d.request("ClassifyEval", { set: "quick" });
    if (result.summary.asks?.emails === 54 && result.summary.questions[2].correct === 49) break;
    await delay(200);
  } while (Date.now() < end);
  const { summary, mismatches } = result;
  assert.equal(summary.present, 54);
  assert.equal(summary.labelled_in_set, 185);
  assert.equal(summary.unlabelled, 6);
  assert.equal(summary.placed_live, 0);
  assert.equal(summary.not_placed, 0);
  assert.deepEqual(summary.questions.map(q => [q.question, q.correct, q.evaluated]), [
    ["who", 53, 53], ["home", 53, 53], ["record", 49, 53],
  ]);
  assert.equal(summary.asks.total.expected, 7);
  assert.equal(summary.asks.total.true_positives, 6);
  assert.equal(summary.asks.reply_owed.counts.true_positives, 4);
  assert.equal(mismatches.length, 5);
  assert.deepEqual(await d.cli("classify", "eval"), { summary, mismatches });
  const lines = async format => (await d.text("classify", "eval", "--format", format)).trim().split("\n");
  assert.deepEqual((await lines("jsonl")).map(s => JSON.parse(s)), [...mismatches, { summary }]);
  assert.deepEqual(await lines("ids"), mismatches.map(m => m.provider_id));
  const csv = await lines("csv");
  assert.equal(csv[0], "scenario,provider_id,question,expected,actual,reason");
  assert.equal(csv.length, 6);
  const full = await d.cli("classify", "eval", "--set", "full", "--compare", "retired-policy");
  assert.equal(full.summary.labelled_in_set, full.summary.present);
  assert.deepEqual(full.mismatches, mismatches);
  assert.equal(full.comparison.available, false);
  assert.equal(full.comparison.requested_version, "retired-policy");
  assert.match(await d.text("classify", "eval", "--set", "full", "--format", "table"), /5 mismatches in 3 clusters/);
});
