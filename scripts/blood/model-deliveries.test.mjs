import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";
import test from "node:test";
import { modelFixture } from "./model.mjs";

test("an explicit scan enriches parcels in place and the preview predicts every model call", async t => {
  const items = [{ name: "Boxes", quantity: 2 }];
  const d = await modelFixture(t, { size: 110, respond() {
    return JSON.stringify({ kind: "parcel", status: "in_transit", merchant: "Goods Store", confidence: 0.88, items });
  } });
  const account_id = d.status.sync_statuses[0].account_id;
  const list = async () => (await d.request("ListDeliveries", { account_id, filter: "all" })).deliveries;
  const scan = async dry_run => (await d.request("ScanDeliveries", { account_id, since_days: 365, dry_run })).summary;
  for (let i = 0; i < 200 && (await list()).length < 5; i++) await delay(200);
  const existing = await list();
  assert.equal(existing.length, 5);
  await d.configure({ overrides: { asks: { enabled: false }, commitments: { enabled: false }, relationship_summary: { enabled: false } } });
  const preview = await scan(true);
  assert.equal(preview.model_calls, 7);
  assert.equal(preview.created, 0);
  assert.equal(preview.updated, 8);
  assert.deepEqual(await list(), existing);
  assert.deepEqual(d.calls, []);
  assert.deepEqual(await scan(false), { ...preview, dry_run: false });
  assert.equal(d.calls.length, preview.model_calls);
  for (const { body } of d.calls) {
    assert.equal(body.max_tokens, 450);
    assert.match(body.messages[1].content, /BEGIN UNTRUSTED EMAIL CONTENT[^]*Subject:[^]*END UNTRUSTED EMAIL CONTENT/);
  }
  const enriched = await list();
  assert.deepEqual(enriched.map(row => row.id), existing.map(row => row.id));
  assert.ok(enriched.some(row => row.items?.[0]?.name === "Boxes"));
  assert.deepEqual(await scan(true), preview);
  assert.equal(d.calls.length, preview.model_calls);
});
