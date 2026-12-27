import assert from "node:assert/strict";
import test from "node:test";
import { fixture } from "./daemon.mjs";

test("source messages, mailbox placement and scans agree for split delivery histories", async t => {
  const d = await fixture(110);
  t.after(d.stop);
  const all = await d.cli("deliveries", "list", "--filter", "all");
  assert.equal(all.length, 5);
  assert.equal(new Set(all.flatMap(row => row.message_ids)).size, 8);
  const tracked = all.find(row => row.tracking_number === "9400111899560438600329");
  assert.equal(tracked.carrier, "usps");
  assert.equal(tracked.status, "out_for_delivery");
  assert.deepEqual(await d.cli("deliveries", "get", tracked.id), tracked);
  for (const row of all) {
    for (const message_id of row.message_ids) {
      const { assessment } = await d.request("GetMessageKind", { message_id });
      assert.equal(assessment.home, "updates");
      assert.equal(assessment.deciding.rule, "delivery");
    }
  }
  const preview = await d.cli("deliveries", "scan", "--since-days", "365", "--dry-run");
  assert.equal(preview.dry_run, true);
  assert.equal(preview.updated, 8);
  assert.equal(preview.created, 0);
  assert.deepEqual(await d.cli("deliveries", "list", "--filter", "all"), all);
  const applied = await d.cli("deliveries", "scan", "--since-days", "365");
  assert.deepEqual(applied, { ...preview, dry_run: false });
  assert.deepEqual((await d.cli("deliveries", "list", "--filter", "all")).map(x => x.id), all.map(x => x.id));
});

test("only a manual delivery resolution can be undone", async t => {
  const d = await fixture(110);
  t.after(d.stop);
  const { deliveries } = await d.request("ListDeliveries", { filter: "all" });
  const confirmed = deliveries.find(x => x.delivered_at);
  const open = deliveries.find(x => x.status === "out_for_delivery");
  await assert.rejects(d.request("ReopenDelivery", { delivery_id: confirmed.id }), /nothing to reopen/i);
  const before = await d.cli("deliveries", "get", open.id);
  const preview = await d.cli("deliveries", "resolve", open.id, "--dry-run");
  assert.equal(preview.status, "delivered");
  assert.deepEqual(await d.cli("deliveries", "get", open.id), before);
  const resolved = await d.cli("deliveries", "resolve", open.id);
  assert.ok(resolved.delivered_at);
  assert.ok(resolved.resolved_at);
  const reopened = await d.cli("deliveries", "reopen", open.id);
  assert.equal(reopened.status, before.status);
  assert.equal(reopened.delivered_at, undefined);
  assert.deepEqual(reopened.message_ids, open.message_ids);
});

test("dismissed shipments stay hidden on rescan and reopen retains provenance", async t => {
  const d = await fixture(110);
  t.after(d.stop);
  const [row] = await d.cli("deliveries", "list", "--filter", "all");
  const request = { delivery_id: row.id };
  assert.equal((await d.request("DismissDelivery", request)).kind, "Ack");
  await d.request("ScanDeliveries", { since_days: 365, dry_run: false });
  const visible = await d.cli("deliveries", "list", "--filter", "all");
  assert.ok(!visible.some(d => d.id === row.id));
  const [dismissed] = await d.cli("deliveries", "list", "--filter", "dismissed");
  assert.equal(dismissed.id, row.id);
  const { delivery } = await d.request("ReopenDelivery", request);
  assert.deepEqual(delivery.message_ids, row.message_ids);
  assert.equal(delivery.dismissed_at, undefined);
});
