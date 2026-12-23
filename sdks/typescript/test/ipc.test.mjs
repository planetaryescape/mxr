import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import {
  BridgeTimeoutError,
  PROTOCOL_VERSION,
  WorkspaceConflictError,
  isAbortError,
  isProtocolMismatchError,
} from "../dist/index.js";
import {
  connectMxrIpc,
  isMxrConnectionError,
  parseIpcAddress,
} from "../dist/node.js";

function encodeFrame(obj) {
  const payload = Buffer.from(JSON.stringify(obj), "utf8");
  const buf = Buffer.allocUnsafe(4 + payload.byteLength);
  buf.writeUInt32BE(payload.byteLength, 0);
  payload.copy(buf, 4);
  return buf;
}

function startFakeIpcServer(listenTarget, onMessage, options = {}) {
  return new Promise((resolve, reject) => {
    const sockets = new Set();
    const server = createServer((socket) => {
      sockets.add(socket);
      let buf = Buffer.alloc(0);
      socket.on("close", () => sockets.delete(socket));
      socket.on("data", (chunk) => {
        buf = Buffer.concat([buf, chunk]);
        while (buf.byteLength >= 4) {
          const len = buf.readUInt32BE(0);
          if (buf.byteLength < 4 + len) return;
          const msg = JSON.parse(buf.subarray(4, 4 + len).toString("utf8"));
          buf = buf.subarray(4 + len);
          const send = (replyObj) => {
            if (!socket.destroyed) socket.write(encodeFrame(replyObj));
          };
          onMessage(msg, { socket, send, sockets });
        }
      });
      options.onConnect?.({
        socket,
        send: (replyObj) => {
          if (!socket.destroyed) socket.write(encodeFrame(replyObj));
        },
      });
    });
    server.once("error", reject);
    const done = () => {
      const addr = server.address();
      resolve({
        server,
        address: typeof addr === "string" ? addr : `tcp://127.0.0.1:${addr.port}`,
        sockets,
        close: () =>
          new Promise((res) => {
            for (const s of sockets) s.destroy();
            server.close(() => res());
          }),
      });
    };
    if (typeof listenTarget === "string") {
      server.listen(listenTarget, done);
    } else {
      server.listen(listenTarget.port ?? 0, listenTarget.host ?? "127.0.0.1", done);
    }
  });
}

function okReply(id, data) {
  return { id, source: "daemon", payload: { type: "Response", status: "Ok", data } };
}

function errReply(id, message, kind = "invalid_request", code = "error") {
  return {
    id,
    source: "daemon",
    payload: { type: "Response", status: "Error", message, kind, code, retryable: false },
  };
}

test("parseIpcAddress parses unix, loopback tcp, and wss and rejects non-loopback tcp", () => {
  assert.deepEqual(parseIpcAddress("unix:///tmp/mxr.sock"), { kind: "unix", path: "/tmp/mxr.sock" });
  assert.deepEqual(parseIpcAddress("/tmp/mxr.sock"), { kind: "unix", path: "/tmp/mxr.sock" });
  assert.deepEqual(parseIpcAddress("tcp://127.0.0.1:9999"), {
    kind: "tcp",
    host: "127.0.0.1",
    port: 9999,
  });
  assert.deepEqual(parseIpcAddress("https://mail.example.test"), {
    kind: "wss",
    origin: "https://mail.example.test",
    url: "wss://mail.example.test/api/v1/remote/ipc",
  });
  assert.throws(() => parseIpcAddress("tcp://example.com:9999"), { code: "invalid_ipc_address" });
  assert.throws(() => parseIpcAddress("http://127.0.0.1:9999"), { code: "invalid_ipc_address" });
});

test("connectMxrIpc speaks UDS framing, checks protocol, retries safe reads, never retries mutations, and handles timeouts/events", async () => {
  const dir = mkdtempSync(join(tmpdir(), "mxr-ipc-test-"));
  const sockPath = join(dir, "mxr.sock");
  let countAttempts = 0;
  let createLabelAttempts = 0;
  let localReadsRestricted = false;
  let currentWorkspace = { workspace_id: "ws-ipc-1", recovery_generation: "gen-1" };
  const attachmentBytes = Buffer.from("ipc-attachment-payload");
  const attachmentSha = createHash("sha256").update(attachmentBytes).digest("hex");

  const srv = await startFakeIpcServer(sockPath, (msg, ctx) => {
    const cmd = msg.payload.cmd;
    if (cmd === "DeclareClient") {
      ctx.send(okReply(msg.id, { kind: "Ack" }));
      return;
    }
    if (cmd === "RestrictToLocalReads") {
      localReadsRestricted = true;
      ctx.send(okReply(msg.id, { kind: "Ack" }));
      return;
    }
    if (cmd === "GetDaemonIdentity") {
      ctx.send(
        okReply(msg.id, {
          kind: "DaemonIdentity",
          protocol_version: PROTOCOL_VERSION,
          daemon_version: "0.6.0",
          daemon_build_id: "test",
          daemon_pid: process.pid,
        }),
      );
      return;
    }
    if (cmd === "GetArchiveWorkspace") {
      ctx.send(okReply(msg.id, { kind: "ArchiveWorkspace", workspace: currentWorkspace }));
      return;
    }
    if (cmd === "Count") {
      countAttempts += 1;
      if (countAttempts === 1) {
        ctx.socket.destroy();
        return;
      }
      ctx.send({
        id: 0,
        source: "daemon",
        payload: { type: "Event", event: "SyncCompleted", account_id: "acc-1", messages_synced: 4 },
      });
      ctx.send({
        id: 0,
        source: "daemon",
        payload: { type: "Event", event: "FutureIpcEvent2099", extra: 123 },
      });
      ctx.send(okReply(msg.id, { kind: "Count", count: 42 }));
      return;
    }
    if (cmd === "CreateLabel") {
      createLabelAttempts += 1;
      ctx.socket.destroy();
      return;
    }
    if (cmd === "ListLabels") {
      return;
    }
    if (cmd === "GetAttachmentTransferMetadata") {
      ctx.send(
        okReply(msg.id, {
          kind: "AttachmentTransferMetadata",
          metadata: {
            message_id: msg.payload.message_id,
            attachment_id: msg.payload.attachment_id,
            filename: "ipc.txt",
            mime_type: "text/plain",
            length_bytes: attachmentBytes.length,
            max_chunk_bytes: 8,
            sha256: attachmentSha,
          },
        }),
      );
      return;
    }
    if (cmd === "ReadAttachmentChunk") {
      const slice = attachmentBytes.subarray(
        msg.payload.offset,
        msg.payload.offset + msg.payload.length,
      );
      ctx.send(
        okReply(msg.id, {
          kind: "AttachmentChunk",
          chunk: {
            message_id: msg.payload.message_id,
            attachment_id: msg.payload.attachment_id,
            offset: msg.payload.offset,
            data_base64: slice.toString("base64"),
          },
        }),
      );
      return;
    }
    if (cmd === "Ping") {
      ctx.send(okReply(msg.id, { kind: "Pong" }));
      return;
    }
    ctx.send(errReply(msg.id, `unhandled ${cmd}`));
  });

  let client;
  try {
    client = await connectMxrIpc({
      socketPath: sockPath,
      localReadsOnly: true,
      timeoutMs: 2_000,
    });
    assert.equal(localReadsRestricted, true);
    assert.deepEqual(client.workspace, currentWorkspace);

    const observedEvents = [];
    const sub = client.subscribeEvents({
      onEvent: (ev) => observedEvents.push(ev),
    });

    const countReply = await client.call({ cmd: "Count", query: "is:unread" });
    assert.equal(countReply.kind, "Count");
    assert.equal(countReply.count, 42);
    assert.equal(countAttempts, 2);
    assert.equal(observedEvents.length, 2);
    assert.equal(observedEvents[0].type, "SyncCompleted");
    assert.equal(observedEvents[1].type, "Unknown");
    assert.equal(observedEvents[1].event, "FutureIpcEvent2099");

    await assert.rejects(
      client.call({ cmd: "CreateLabel", name: "never-retry" }),
      { code: "network_error" },
    );
    assert.equal(createLabelAttempts, 1);

    await assert.rejects(
      client.call({ cmd: "ListLabels" }, { timeoutMs: 60 }),
      (err) => err instanceof BridgeTimeoutError,
    );
    const afterTimeout = await client.call({ cmd: "Ping" });
    assert.equal(afterTimeout.kind, "Pong");

    const controller = new AbortController();
    setTimeout(() => controller.abort(), 30);
    await assert.rejects(
      client.call({ cmd: "ListLabels" }, { signal: controller.signal }),
      isAbortError,
    );

    const downloaded = await client.downloadAttachment({
      messageId: "m-ipc",
      attachmentId: "a-ipc",
    });
    assert.deepEqual(Buffer.from(downloaded.bytes), attachmentBytes);

    const pinned = client.forWorkspace(currentWorkspace);
    currentWorkspace = { workspace_id: "ws-ipc-2", recovery_generation: "gen-2" };
    await assert.rejects(
      pinned.call({ cmd: "ListAccounts" }),
      (err) => err instanceof WorkspaceConflictError,
    );

    sub.close();
    await sub.done;
  } finally {
    await client?.close();
    await srv.close();
    rmSync(dir, { recursive: true, force: true });
  }
});

test("connectMxrIpc authenticates over loopback TCP and rejects protocol mismatches", async () => {
  let seenToken;
  let advertisedProtocol = PROTOCOL_VERSION;
  const srv = await startFakeIpcServer({ host: "127.0.0.1", port: 0 }, (msg, ctx) => {
    const cmd = msg.payload.cmd;
    if (cmd === "Authenticate") {
      seenToken = msg.payload.token;
      ctx.send(okReply(msg.id, { kind: "Authenticated" }));
      return;
    }
    if (cmd === "DeclareClient") {
      ctx.send(okReply(msg.id, { kind: "Ack" }));
      return;
    }
    if (cmd === "GetDaemonIdentity") {
      ctx.send(
        okReply(msg.id, {
          kind: "DaemonIdentity",
          protocol_version: advertisedProtocol,
          daemon_version: "0.6.0",
          daemon_build_id: "test",
          daemon_pid: process.pid,
        }),
      );
      return;
    }
    if (cmd === "GetArchiveWorkspace") {
      ctx.send(
        okReply(msg.id, {
          kind: "ArchiveWorkspace",
          workspace: { workspace_id: "ws-tcp", recovery_generation: "gen-1" },
        }),
      );
      return;
    }
    if (cmd === "Ping") {
      ctx.send(okReply(msg.id, { kind: "Pong" }));
    }
  });

  try {
    const client = await connectMxrIpc({
      address: srv.address,
      token: "tcp-secret",
    });
    assert.equal(seenToken, "tcp-secret");
    assert.equal((await client.call({ cmd: "Ping" })).kind, "Pong");
    await client.close();

    advertisedProtocol = 1;
    await assert.rejects(
      connectMxrIpc({ address: srv.address, token: "tcp-secret" }),
      isProtocolMismatchError,
    );
  } finally {
    await srv.close();
  }
});

test("connectMxrIpc selects own-host local socket and enforces selection_changed", async () => {
  const dir = mkdtempSync(join(tmpdir(), "mxr-ipc-select-"));
  const sockPath = join(dir, "mxr.sock");
  const ws = { workspace_id: "ws-own", recovery_generation: "gen-own" };
  writeFileSync(
    join(dir, "client-connection.json"),
    JSON.stringify({
      generation: 1,
      selected: {
        origin: "https://unreachable.example.test",
        client_id: "cli-1",
        host_id: "host-own",
        workspace_id: ws.workspace_id,
        recovery_generation: ws.recovery_generation,
        capabilities: ["mail_read"],
        mail_secret: "b".repeat(64),
      },
      cleanup: [],
    }),
  );

  const srv = await startFakeIpcServer(sockPath, (msg, ctx) => {
    const cmd = msg.payload.cmd;
    if (cmd === "DeclareClient") ctx.send(okReply(msg.id, { kind: "Ack" }));
    else if (cmd === "GetDaemonIdentity") {
      ctx.send(
        okReply(msg.id, {
          kind: "DaemonIdentity",
          protocol_version: PROTOCOL_VERSION,
          daemon_version: "0.6.0",
          daemon_build_id: "test",
          daemon_pid: process.pid,
        }),
      );
    } else if (cmd === "GetArchiveWorkspace") {
      ctx.send(okReply(msg.id, { kind: "ArchiveWorkspace", workspace: ws }));
    } else if (cmd === "Ping") {
      ctx.send(okReply(msg.id, { kind: "Pong" }));
    }
  });

  try {
    const client = await connectMxrIpc({ configDir: dir, env: {} });
    assert.equal(client.kind, "local");
    assert.equal(client.ownHost, true);
    assert.equal((await client.call({ cmd: "Ping" })).kind, "Pong");

    writeFileSync(
      join(dir, "client-connection.json"),
      JSON.stringify({ generation: 2, selected: null, cleanup: [] }),
    );
    await assert.rejects(
      client.call({ cmd: "Ping" }),
      (err) => isMxrConnectionError(err) && err.code === "selection_changed",
    );
    await client.close();
  } finally {
    await srv.close();
    rmSync(dir, { recursive: true, force: true });
  }
});
