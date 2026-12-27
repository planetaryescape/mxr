import assert from "node:assert/strict";
import { test } from "node:test";
import { writeFile } from "node:fs/promises";
import { join } from "node:path";
import { connect, fixture } from "./daemon.mjs";

test("live IPC, SSE and replay describe the same delivery", { timeout: 60000 }, async t => {
  const daemon = await fixture();
  t.after(daemon.stop);
  const writer = await connect(daemon.socketPath);
  t.after(writer.close);
  const current = await daemon.request("GetEventChanges");
  assert.deepEqual(current.events, []);
  assert.equal(current.reset_required, false);
  const live = await daemon.http("/events/stream", { headers: { "last-event-id": current.cursor } });
  assert.equal(live.status, 200);
  const reader = live.body.getReader();
  t.after(() => reader.cancel().catch(() => {}));
  await writeFile(join(daemon.rootDir, "spool", "arrival.msg"), "Thread: budget\nFrom: Pat <pat@example.net>\nSubject: Travel\n\nSableharbour");
  await writer.request("SyncNow", { account_id: daemon.status.sync_statuses[0].account_id, background: false });
  const message = await daemon.receive();
  assert.equal(message.payload.type, "Event");
  const replay = await daemon.request("GetEventChanges", { since: current.cursor, limit: 1 });
  assert.equal(replay.events.length, 1);
  assert.equal(replay.events[0].event.event, message.payload.event);
  assert.equal(replay.cursor, replay.events[0].cursor);
  let stream = "";
  const decoder = new TextDecoder();
  while (!stream.includes("\n\n")) {
    const chunk = await reader.read();
    assert.equal(chunk.done, false);
    stream += decoder.decode(chunk.value, { stream: true });
  }
  const first = stream.split("\n\n")[0].split("\n");
  assert.equal(first[0], "id: " + replay.cursor);
  assert.equal(first[1], "event: daemon");
  assert.deepEqual(JSON.parse(first[2].slice(6)), replay.events[0].event);
  const rest = await (await daemon.http("/changes?since=" + encodeURIComponent(replay.cursor))).json();
  assert.ok(rest.events.every(item => item.seq > replay.events[0].seq));
  const stale = await daemon.request("GetEventChanges", { since: "previous-boot:1" });
  assert.equal(stale.reset_required, true);
  assert.deepEqual(stale.events, []);
  const found = await daemon.request("Count", { query: "Sableharbour", account_id: null });
  assert.equal(found.count, 1);
});
