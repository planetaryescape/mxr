import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";
import test from "node:test";
import { modelFixture } from "./model.mjs";

const overrides = { asks: { enabled: false }, commitments: { enabled: false }, delivery_extraction: { enabled: false } };

test("a bulk profile rebuild refuses cloud history before selecting messages", async t => {
  const d = await modelFixture(t);
  await d.configure({ overrides, base_url: "https://models.invalid/v1" });
  const account_id = d.status.sync_statuses[0].account_id;
  for (const dry_run of [true, false]) {
    await assert.rejects(d.request("RebuildRelationshipProfiles", { account_id, since_days: 365, dry_run }), /allow_cloud_relationship_data/);
  }
  assert.deepEqual(d.calls, []);
});

test("history needs an explicit rebuild and a saved summary reduces the next preview by one", async t => {
  const d = await modelFixture(t, { size: 1200, respond({ body }) {
    if (!body.messages[0].content.includes("inspectable relationship")) return "{}";
    const summary = { text: "  Pairs on product launches.  ", known_topics: [" Health ", "", " Finance "] };
    return ["```json", JSON.stringify(summary), "```"].join("\n");
  } });
  const account_id = d.status.sync_statuses[0].account_id;
  const email = "jon@papertrail.example";
  const preview = async () => (await d.request("RebuildRelationshipProfiles", {
    account_id, since_days: 1000, dry_run: true,
  }, undefined, 90000)).summary;
  const rebuild = async () => (await d.request("RebuildRelationshipProfile", { account_id, email }, undefined, 90000)).profile;
  const calls = () => d.calls.filter(({ body }) => body.messages[0].content.includes("inspectable relationship"));
  await d.configure({ overrides });
  const before = await preview();
  assert.ok(before.contacts > 0);
  assert.ok(before.model_calls > 0);
  const held = async () => (await d.snapshot()).backfill_held.find(row => row.job === "relationship_summary").inputs;
  for (let i = 0; i < 100 && !(await held()); i++) await delay(100);
  assert.ok(await held());
  assert.deepEqual(calls(), []);
  const profile = await rebuild();
  assert.equal(profile.summary.text, "Pairs on product launches.");
  assert.deepEqual(profile.summary.known_topics, ["Health", "Finance"]);
  assert.equal(profile.summary.source_hash, profile.style.source_hash);
  assert.equal((await rebuild()).summary.computed_at, profile.summary.computed_at);
  assert.equal(calls().length, 1);
  const { messages } = calls()[0].body;
  assert.equal(messages.length, 1);
  assert.match(messages[0].content, /BEGIN UNTRUSTED EMAIL CONTENT[^]*user_to_them[^]*them_to_user[^]*END UNTRUSTED EMAIL CONTENT/);
  assert.deepEqual(await preview(), { ...before, model_calls: before.model_calls - 1 });
});
