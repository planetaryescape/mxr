import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { readdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { fixture } from "./daemon.mjs";

async function waitForJob(daemon, job_id) {
  for (let attempt = 0; attempt < 150; attempt++) {
    const { job } = await daemon.request("GetJob", { job_id });
    if (job.finished_at) return job;
    await delay(30);
  }
  assert.fail("Job did not finish");
}

test("single-use selection tokens freeze exact matches and prevent duplicate dispatch on retry", async t => {
  const daemon = await fixture();
  t.after(daemon.stop);
  const query = "is:inbox is:unread";
  const fields = { selection: { kind: "search", query }, mutation: { mutation: "Archive", message_ids: [] } };
  const { preview } = await daemon.request("PreviewSelection", fields);
  assert.equal(preview.count, 1);
  assert.equal(preview.threads, 1);
  assert.equal(preview.sample.length, 1);
  assert.ok(preview.expires_at > Date.now());
  const spool = join(daemon.rootDir, "spool");
  await writeFile(join(spool, "new.msg"), "Subject: New arrival\n\nAfter the preview\n");
  await daemon.cli("sync", "--all", "--wait");
  assert.equal((await daemon.cli("count", query)).count, 2);
  const input = { ...fields, job_id: randomUUID(), preview_token: preview.preview_token };
  const start = args => daemon.request("StartSelectionJob", args);
  await assert.rejects(start({ ...input, mutation: { mutation: "ReadAndArchive", message_ids: [] } }));
  assert.equal((await start(input)).job.job_id, input.job_id);
  const job = await waitForJob(daemon, input.job_id);
  assert.equal(job.status, "succeeded");
  assert.equal(job.progress.succeeded, 1);
  assert.deepEqual(job.undo_ids, []);
  assert.equal(job.undo_id_count, undefined);
  await assert.rejects(start({ ...input, job_id: randomUUID() }));
  assert.deepEqual((await start(input)).job, job);
  const remaining = await daemon.searchEnvelopes(query);
  assert.deepEqual(remaining.map(m => m.subject), ["New arrival"]);
  assert.equal((await readdir(spool)).filter(f => f.startsWith("mutation-dispatched-")).length, 1);
});

test("explicit background jobs expose undo IDs on detail and counts in history", async t => {
  const daemon = await fixture();
  t.after(daemon.stop);
  const query = "is:inbox is:unread";
  const { job: started } = await daemon.cli("read", "--search", query, "--yes", "--async");
  const job = await waitForJob(daemon, started.job_id);
  assert.equal(job.status, "succeeded");
  assert.equal(job.undo_ids.length, 1);
  const { jobs } = await daemon.request("ListJobs");
  assert.equal(jobs.length, 1);
  assert.deepEqual(jobs[0].undo_ids, []);
  assert.equal(jobs[0].undo_id_count, 1);
  assert.equal((await daemon.cli("count", query)).count, 0);
  await daemon.request("UndoMutation", { mutation_id: job.undo_ids[0] });
  assert.equal((await daemon.cli("count", query)).count, 1);
});

test("a second process cannot take a running profile", async t => {
  const daemon = await fixture();
  t.after(daemon.stop);
  await assert.rejects(daemon.cli("daemon", "--foreground", "--no-bridge"), /Cannot lock the profile/);
  assert.equal((await daemon.request("Ping")).kind, "Pong");
});
