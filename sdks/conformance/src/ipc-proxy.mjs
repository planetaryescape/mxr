import { rmSync } from "node:fs";
import { createConnection, createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";

function encodeFrame(obj) {
  const payload = Buffer.from(JSON.stringify(obj), "utf8");
  const out = Buffer.allocUnsafe(4 + payload.byteLength);
  out.writeUInt32BE(payload.byteLength, 0);
  payload.copy(out, 4);
  return out;
}

function attachFrameReader(socket, onFrame) {
  let buf = Buffer.alloc(0);
  socket.on("data", (chunk) => {
    buf = Buffer.concat([buf, chunk]);
    while (buf.byteLength >= 4) {
      const len = buf.readUInt32BE(0);
      if (len === 0 || len > 16 * 1024 * 1024) {
        socket.destroy();
        return;
      }
      if (buf.byteLength < 4 + len) return;
      const body = buf.subarray(4, 4 + len).toString("utf8");
      buf = buf.subarray(4 + len);
      try {
        onFrame(JSON.parse(body));
      } catch {
        socket.destroy();
        return;
      }
    }
  });
}

export async function startIpcFaultProxy(upstreamSocketPath, options = {}) {
  const socketPath =
    options.socketPath ??
    join(
      tmpdir(),
      `mxr-ipc-proxy-${process.pid}-${Date.now()}-${Math.random().toString(16).slice(2, 8)}.sock`,
    );

  const state = {
    protocolOverride: options.protocolOverride ?? null,
    workspaceOverride: options.workspaceOverride ?? null,
    dropNextSafeReads: options.dropNextSafeReads ?? 0,
    dropMutations: options.dropMutations ?? false,
    stallCommands: new Set(options.stallCommands ?? []),
    eventScript: options.eventScript ?? null,
    counts: {
      connections: 0,
      safeReads: 0,
      mutations: 0,
    },
  };

  const activeSockets = new Set();

  const server = createServer((clientSocket) => {
    state.counts.connections += 1;
    const connNumber = state.counts.connections;
    activeSockets.add(clientSocket);

    const upstream = createConnection({ path: upstreamSocketPath });
    activeSockets.add(upstream);

    let declared = false;
    let eventScriptTriggered = false;

    const sendToClient = (frame) => {
      if (!clientSocket.destroyed) {
        clientSocket.write(encodeFrame(frame));
      }
    };
    const sendToUpstream = (frame) => {
      if (!upstream.destroyed) {
        upstream.write(encodeFrame(frame));
      }
    };

    const cleanup = () => {
      activeSockets.delete(clientSocket);
      activeSockets.delete(upstream);
      if (!clientSocket.destroyed) clientSocket.destroy();
      if (!upstream.destroyed) upstream.destroy();
    };
    clientSocket.on("close", cleanup);
    clientSocket.on("error", cleanup);
    upstream.on("close", cleanup);
    upstream.on("error", cleanup);

    attachFrameReader(clientSocket, (frame) => {
      if (frame.payload?.type !== "Request") {
        sendToUpstream(frame);
        return;
      }
      const cmd = frame.payload.cmd;

      if (state.stallCommands.has(cmd)) {
        return;
      }

      if (cmd === "GetDaemonIdentity" && state.protocolOverride !== null) {
        sendToClient({
          id: frame.id,
          source: "daemon",
          payload: {
            type: "Response",
            status: "Ok",
            data: {
              kind: "DaemonIdentity",
              protocol_version: state.protocolOverride,
              daemon_version: "0.0.1",
              daemon_build_id: "proxy-incompatible",
              daemon_pid: process.pid,
            },
          },
        });
        return;
      }

      if (cmd === "GetArchiveWorkspace" && state.workspaceOverride !== null) {
        sendToClient({
          id: frame.id,
          source: "daemon",
          payload: {
            type: "Response",
            status: "Ok",
            data: {
              kind: "ArchiveWorkspace",
              workspace: state.workspaceOverride,
            },
          },
        });
        return;
      }

      if (cmd === "Count" || cmd === "ListAccounts") {
        state.counts.safeReads += 1;
        if (state.dropNextSafeReads > 0) {
          state.dropNextSafeReads -= 1;
          cleanup();
          return;
        }
      }

      if (cmd === "CreateLabel") {
        state.counts.mutations += 1;
        if (state.dropMutations) {
          cleanup();
          return;
        }
      }

      if (cmd === "DeclareClient") {
        declared = true;
      }
      sendToUpstream(frame);
    });

    attachFrameReader(upstream, (frame) => {
      if (
        frame.payload?.type === "Response" &&
        frame.payload.status === "Ok" &&
        frame.payload.data?.kind === "Status" &&
        state.protocolOverride !== null
      ) {
        frame.payload.data.protocol_version = state.protocolOverride;
      }
      sendToClient(frame);
      const replyKind =
        frame.payload?.type === "Response" && frame.payload.status === "Ok"
          ? frame.payload.data?.kind
          : undefined;
      const triggerOnPing = connNumber === 1 && replyKind === "Pong";
      const triggerOnReconnect =
        connNumber >= 2 &&
        (replyKind === "DaemonIdentity" || replyKind === "Status" || replyKind === "Pong");
      if (declared && !eventScriptTriggered && state.eventScript && (triggerOnPing || triggerOnReconnect)) {
        eventScriptTriggered = true;
        setTimeout(() => {
          if (!clientSocket.destroyed) {
            state.eventScript(connNumber, sendToClient, cleanup);
          }
        }, 40);
      }
    });
  });

  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(socketPath, resolve);
  });

  return {
    socketPath,
    state,
    close: async () => {
      for (const s of [...activeSockets]) s.destroy();
      await new Promise((resolve) => server.close(() => resolve()));
      rmSync(socketPath, { force: true });
    },
  };
}
