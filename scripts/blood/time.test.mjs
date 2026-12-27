import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { fixture } from "./daemon.mjs";

const now = "2024-05-07T13:00:00Z";
const zone = "Europe/London";
const resolve = (d, input, anchor = now) => d.request("ResolveTime", { input, now: anchor, time_zone: zone });

test("the Rust natural time phrase table resolves to the same London wall times", async t => {
  const d = await fixture();
  t.after(d.stop);
  const source = await readFile("core/core/src/natural_time/tests.rs", "utf8");
  const table = source.split("fn phrase_table() {")[1].split("];")[0];
  const cases = [...table.matchAll(/\("([^"]+)", "(\w+ \d{4}-\d\d-\d\d \d\d:\d\d)"\)/g)];
  assert.ok(cases.length >= 75);
  const mismatches = [];
  for (const [, input, expected] of cases) {
    const { resolution, error } = await resolve(d, input);
    const local = resolution?.choices[0].local;
    const value = local?.slice(0, 16).replace("T", " ");
    if (value !== expected.slice(4)) mismatches.push({ input, expected, value, error });
  }
  assert.deepEqual(mismatches, []);
});

test("time previews agree across CLI, HTTP and IPC at ambiguous hours and DST boundaries", async t => {
  const d = await fixture();
  t.after(d.stop);
  const input = "fri 3";
  const { resolution } = await resolve(d, input);
  assert.equal(resolution.description, "Friday 10 May, 15:00");
  assert.deepEqual(resolution.choices.map(x => x.label), ["15:00", "03:00"]);
  const viaCli = await d.cli("time", "fri", "3", "--now", now, "--time-zone", zone);
  assert.deepEqual(viaCli.resolution, resolution);
  const response = await d.http("/mail/time/resolve?" + new URLSearchParams({ input, now, time_zone: zone }));
  assert.equal(response.status, 200);
  assert.deepEqual((await response.json()).resolution, resolution);
  const spring = "2024-03-30T12:00:00Z";
  const gap = (await resolve(d, "tomorrow 1:30am", spring)).resolution;
  assert.equal(gap.at, "2024-03-31T01:30:00Z");
  assert.equal(gap.choices[0].time_label, "02:30");
  assert.ok(gap.choices[0].note);
  assert.equal((await resolve(d, "in 1d", spring)).resolution.choices[0].time_label, "12:00");
  assert.equal((await resolve(d, "in 24h", spring)).resolution.choices[0].time_label, "13:00");
  const fall = (await resolve(d, "tomorrow 1:30am", "2024-10-26T12:00:00Z")).resolution;
  assert.equal(fall.at, "2024-10-27T00:30:00Z");
  assert.ok(fall.choices[0].note);
  for (const [input, kind] of [["  ", "empty"], ["today", "needs_time"], ["fri tomorrow", "conflict"], ["31 feb", "invalid_date"], ["today 9am", "in_past"], ["in -1h", "in_past"], ["25:00", "unrecognized"], ["999999w ".repeat(20), "out_of_range"]]) {
    assert.equal((await resolve(d, input)).error.kind, kind, input);
  }
  await assert.rejects(d.request("ResolveTime", { input, time_zone: "../etc/localtime" }));
});
