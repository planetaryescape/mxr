import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { test } from "node:test";

import {
  BridgeTimeoutError,
  ProtocolMismatchError,
  checkBridgeProtocol,
  downloadAttachment,
  isAbortError,
  isMxrError,
  isProtocolMismatchError,
  listCalDavEvents,
  previewArchive,
  submitArchive,
  uploadAttachment,
  waitForArchive,
  waitForJob,
} from "../dist/index.js";
import { createFakeMxrBridge } from "../dist/testing.js";

function sha256(bytes) {
  return createHash("sha256").update(bytes).digest("hex");
}

test("downloadAttachment reassembles multi-chunk bytes, verifies SHA-256, and reports progress", async () => {
  const payload = new Uint8Array(25);
  for (let i = 0; i < payload.length; i += 1) payload[i] = (i * 17 + 3) & 0xff;
  const digest = sha256(payload);
  const bridge = createFakeMxrBridge();

  bridge.on("POST", "/api/v1/mail/attachments/transfer/metadata", (req) => {
    assert.deepEqual(req.body, { message_id: "msg-1", attachment_id: "att-1" });
    return {
      message_id: "msg-1",
      attachment_id: "att-1",
      filename: "report.bin",
      mime_type: "application/octet-stream",
      length_bytes: payload.length,
      max_chunk_bytes: 10,
      sha256: digest,
    };
  });

  bridge.on("GET", "/api/v1/mail/attachments/transfer/chunk", (req) => {
    const offset = Number(req.query.get("offset"));
    const length = Number(req.query.get("length"));
    return {
      message_id: "msg-1",
      attachment_id: "att-1",
      offset,
      data_base64: Buffer.from(payload.subarray(offset, offset + length)).toString("base64"),
    };
  });

  const progress = [];
  const result = await bridge.client.downloadAttachment(
    { messageId: "msg-1", attachmentId: "att-1" },
    { onProgress: (p) => progress.push(p) },
  );

  assert.equal(result.filename, "report.bin");
  assert.equal(result.mimeType, "application/octet-stream");
  assert.equal(result.lengthBytes, 25);
  assert.equal(result.sha256, digest);
  assert.deepEqual(result.bytes, payload);
  assert.deepEqual(progress, [
    { receivedBytes: 10, totalBytes: 25 },
    { receivedBytes: 20, totalBytes: 25 },
    { receivedBytes: 25, totalBytes: 25 },
  ]);
  bridge.close();
});

test("downloadAttachment handles 0-byte attachments and rejects corrupted SHA-256 or mismatched chunks", async () => {
  const empty = new Uint8Array(0);
  const bridge = createFakeMxrBridge();

  bridge.once("POST", "/api/v1/mail/attachments/transfer/metadata", () => ({
    message_id: "msg-0",
    attachment_id: "att-0",
    filename: "empty.txt",
    mime_type: "text/plain",
    length_bytes: 0,
    max_chunk_bytes: 1024,
    sha256: sha256(empty),
  }));

  const emptyResult = await downloadAttachment(bridge.client, {
    messageId: "msg-0",
    attachmentId: "att-0",
  });
  assert.equal(emptyResult.lengthBytes, 0);
  assert.equal(emptyResult.bytes.byteLength, 0);

  bridge.once("POST", "/api/v1/mail/attachments/transfer/metadata", () => ({
    message_id: "msg-bad",
    attachment_id: "att-bad",
    filename: "corrupt.txt",
    mime_type: "text/plain",
    length_bytes: 4,
    max_chunk_bytes: 4,
    sha256: "0".repeat(64),
  }));
  bridge.once("GET", "/api/v1/mail/attachments/transfer/chunk", () => ({
    message_id: "msg-bad",
    attachment_id: "att-bad",
    offset: 0,
    data_base64: Buffer.from("test").toString("base64"),
  }));

  await assert.rejects(
    downloadAttachment(bridge.client, { messageId: "msg-bad", attachmentId: "att-bad" }),
    (err) => isMxrError(err) && err.code === "attachment_integrity_error",
  );
  bridge.close();
});

test("uploadAttachment executes begin, chunked base64 writes, and finalize with SHA-256", async () => {
  const payload = new TextEncoder().encode("hello portable attachment upload");
  const expectedDigest = sha256(payload);
  const bridge = createFakeMxrBridge();
  const receivedChunks = [];

  bridge.on("POST", "/api/v1/mail/compose/session/attachment", (req) => {
    const body = req.body;
    if (body.operation === "begin") {
      assert.equal(body.metadata.sha256, expectedDigest);
      assert.equal(body.metadata.length_bytes, payload.byteLength);
      return { draft_id: "draft-1", revision: 4 };
    }
    if (body.operation === "chunk") {
      receivedChunks.push({
        offset: body.offset,
        bytes: Buffer.from(body.content_base64, "base64"),
      });
      return { ok: true };
    }
    if (body.operation === "finalize") {
      assert.equal(body.expected_revision, 4);
      return {
        path: `mxr-resource:${body.resource_id}/notes.txt`,
        filename: "notes.txt",
        size_bytes: payload.byteLength,
        draft_id: "draft-1",
        revision: 5,
      };
    }
    throw new Error(`unexpected operation ${body.operation}`);
  });

  const sentProgress = [];
  const uploaded = await uploadAttachment(
    bridge.client,
    {
      draftId: "draft-1",
      draftPath: "/tmp/draft.md",
      accountId: "acc-1",
      filename: "notes.txt",
      mimeType: "text/plain",
      bytes: payload,
      chunkSizeBytes: 12,
    },
    { onProgress: (p) => sentProgress.push(p) },
  );

  assert.equal(uploaded.revision, 5);
  assert.equal(uploaded.sha256, expectedDigest);
  assert.equal(receivedChunks.length, 3);
  assert.deepEqual(Buffer.concat(receivedChunks.map((c) => c.bytes)), Buffer.from(payload));
  assert.deepEqual(sentProgress, [
    { sentBytes: 12, totalBytes: payload.byteLength },
    { sentBytes: 24, totalBytes: payload.byteLength },
    { sentBytes: payload.byteLength, totalBytes: payload.byteLength },
  ]);

  await assert.rejects(
    uploadAttachment(bridge.client, {
      draftId: "draft-1",
      draftPath: "/tmp/draft.md",
      accountId: "acc-1",
      filename: "huge.bin",
      mimeType: "application/octet-stream",
      bytes: new Uint8Array(25 * 1024 * 1024 + 1),
    }),
    (err) => isMxrError(err) && err.code === "attachment_too_large",
  );
  bridge.close();
});

test("previewArchive, submitArchive, and waitForArchive run the full recoverable workflow", async () => {
  const bridge = createFakeMxrBridge();
  const baseOp = {
    identity: {
      workspace: { workspace_id: "ws-test-1", recovery_generation: "gen-test-1" },
      caller_id: "caller-1",
      operation_id: "op-1",
    },
    review_id: "rev-1",
    mutation_id: "mut-1",
    accepted: false,
    running: false,
    undo_available: false,
    started_at: 100,
    items: [
      {
        message_id: "m-1",
        account_id: "acc-1",
        provider_id: "p-1",
        was_inbox: true,
        prior_flags_bits: 0,
        prior_label_provider_ids: [],
        state: "pending",
      },
    ],
  };

  bridge.on("POST", "/api/v1/mail/archive-operations/preview", (req) => ({
    kind: "ArchiveOperation",
    operation: { ...baseOp, identity: req.body.identity },
  }));
  bridge.on("POST", "/api/v1/mail/archive-operations/submit", (req) => ({
    kind: "ArchiveOperation",
    operation: { ...baseOp, identity: req.body.identity, accepted: true, running: true },
  }));

  let polls = 0;
  bridge.on("POST", "/api/v1/mail/archive-operations/query", (req) => {
    polls += 1;
    const done = polls >= 2;
    return {
      kind: "ArchiveOperation",
      operation: {
        ...baseOp,
        identity: req.body.identity,
        accepted: true,
        running: !done,
        undo_available: done,
        items: [{ ...baseOp.items[0], state: done ? "completed" : "pending" }],
      },
    };
  });

  const reviewed = await previewArchive(bridge.client, { messageIds: ["m-1"] });
  assert.equal(reviewed.accepted, false);

  const submitted = await submitArchive(bridge.client, reviewed);
  assert.equal(submitted.accepted, true);
  assert.equal(submitted.running, true);

  const settled = await waitForArchive(bridge.client, submitted.identity, { pollIntervalMs: 5 });
  assert.equal(settled.running, false);
  assert.equal(settled.items[0].state, "completed");
  assert.equal(polls, 2);
  bridge.close();
});

test("waitForJob polls until terminal status, resolves failed jobs, and enforces timeout and abort", async () => {
  const bridge = createFakeMxrBridge();
  let calls = 0;
  bridge.on("GET", "/api/v1/mail/jobs/job-ok", () => {
    calls += 1;
    const status = calls === 1 ? "queued" : calls === 2 ? "running" : "succeeded";
    return {
      kind: "Job",
      job: {
        job_id: "job-ok",
        kind: "mutation.archive",
        status,
        progress: { total: 1, completed: status === "succeeded" ? 1 : 0, succeeded: status === "succeeded" ? 1 : 0, skipped: 0, failed: 0 },
        started_at: 1,
      },
    };
  });

  const succeeded = await waitForJob(bridge.client, "job-ok", { pollIntervalMs: 5 });
  assert.equal(succeeded.status, "succeeded");
  assert.equal(calls, 3);

  bridge.on("GET", "/api/v1/mail/jobs/job-fail", () => ({
    kind: "Job",
    job: {
      job_id: "job-fail",
      kind: "mutation.archive",
      status: "failed",
      error: "provider rejected",
      progress: { total: 1, completed: 1, succeeded: 0, skipped: 0, failed: 1 },
      started_at: 1,
    },
  }));
  const failed = await bridge.client.waitForJob("job-fail", { pollIntervalMs: 5 });
  assert.equal(failed.status, "failed");
  assert.equal(failed.error, "provider rejected");

  bridge.on("GET", "/api/v1/mail/jobs/job-stuck", () => ({
    kind: "Job",
    job: {
      job_id: "job-stuck",
      kind: "mutation.archive",
      status: "running",
      progress: { total: 1, completed: 0, succeeded: 0, skipped: 0, failed: 0 },
      started_at: 1,
    },
  }));

  await assert.rejects(
    waitForJob(bridge.client, "job-stuck", { pollIntervalMs: 15, timeoutMs: 40 }),
    (err) => err instanceof BridgeTimeoutError,
  );

  const controller = new AbortController();
  setTimeout(() => controller.abort(), 20);
  await assert.rejects(
    waitForJob(bridge.client, "job-stuck", { pollIntervalMs: 100, signal: controller.signal }),
    isAbortError,
  );
  bridge.close();
});

test("checkBridgeProtocol accepts compatible bridges and rejects protocol mismatches", async () => {
  const bridge = createFakeMxrBridge();
  const ok = await checkBridgeProtocol(bridge.client);
  assert.equal(ok.status, "ok");

  bridge.setProtocolVersion(1, 1);
  await assert.rejects(
    bridge.client.checkProtocol(),
    (err) =>
      isProtocolMismatchError(err) &&
      err instanceof ProtocolMismatchError &&
      err.remoteVersion === 1,
  );
  bridge.close();
});

test("listCalDavEvents forwards time window and limit query parameters", async () => {
  const bridge = createFakeMxrBridge();
  let seenQuery = null;
  bridge.on("GET", "/api/v1/mail/caldav/events", (req) => {
    seenQuery = req.query;
    return {
      kind: "CalDavEvents",
      connected: true,
      host: "calendar.zoho.eu",
      events: [
        {
          uid: "ev-1",
          href: "/caldav/user/events/ev-1.ics",
          title: "Team standup",
          starts_at_utc: 1_780_000_000,
          ends_at_utc: 1_780_003_600,
          all_day: false,
        },
      ],
    };
  });

  const data = await listCalDavEvents(bridge.client, {
    startUtc: 1_779_900_000,
    endUtc: 1_780_500_000,
    limit: 50,
  });
  assert.equal(data.connected, true);
  assert.equal(data.host, "calendar.zoho.eu");
  assert.equal(data.events.length, 1);
  assert.equal(data.events[0].title, "Team standup");
  assert.equal(seenQuery?.get("start_utc"), "1779900000");
  assert.equal(seenQuery?.get("end_utc"), "1780500000");
  assert.equal(seenQuery?.get("limit"), "50");
  bridge.close();
});
