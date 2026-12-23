#!/usr/bin/env node
import { createInterface } from "node:readline";

import {
  expectReply,
  isAbortError,
  isBridgeNetworkError,
  isBridgeTimeoutError,
  isMxrConnectionError,
  isMxrIpcError,
  isProtocolMismatchError,
  isWorkspaceConflictError,
} from "../../typescript/dist/index.js";
import { connectMxrIpc } from "../../typescript/dist/node.js";

function classifyError(error) {
  if (isAbortError(error)) return "cancelled";
  if (isProtocolMismatchError(error)) return "protocol_mismatch";
  if (isMxrConnectionError(error)) {
    if (error.code === "selection_changed") return "selection_changed";
    if (error.code === "remote_incompatible") return "protocol_mismatch";
    return error.code;
  }
  if (isWorkspaceConflictError(error)) return "workspace_conflict";
  if (isBridgeTimeoutError(error)) return "timeout";
  if (isMxrIpcError(error)) {
    if (error.code === "workspace_conflict") return "workspace_conflict";
    return error.code || "daemon_error";
  }
  if (isBridgeNetworkError(error)) return "network_error";
  return "unknown";
}

let client = null;
let activeView = null;

async function handle(req) {
  switch (req.op) {
    case "capabilities":
      return {
        name: "mxr-sdk-ts-ipc",
        version: "0.1.7",
        language: "typescript",
        transports: ["ipc"],
        features: {
          selection_discovery: true,
          own_host_selection: true,
          token_refresh: false,
          cancellation: true,
          live_events: true,
          archive_workflow: true,
          attachments: true,
        },
      };

    case "connect": {
      if (client) {
        await client.close();
        client = null;
        activeView = null;
      }
      if (req.use_discovery) {
        client = await connectMxrIpc({
          env: process.env,
          timeoutMs: req.timeout_ms ?? 10_000,
        });
      } else {
        client = await connectMxrIpc({
          socketPath: req.socket_path,
          timeoutMs: req.timeout_ms ?? 10_000,
          workspace: req.workspace,
        });
      }
      activeView = client;
      return {
        connected: true,
        kind: client.kind,
        own_host: client.ownHost,
        workspace: client.workspace ?? null,
        protocol_version: client.protocolVersion,
      };
    }

    case "pin_workspace": {
      activeView = client.forWorkspace(req.workspace);
      return { pinned: true };
    }

    case "status": {
      const status = expectReply(await activeView.call({ cmd: "GetStatus" }), "Status");
      return {
        ok: true,
        protocol_version: status.protocol_version,
      };
    }

    case "safe_read": {
      const reply = expectReply(
        await activeView.call(
          { cmd: "Count", query: "is:inbox", account_id: null },
          { timeoutMs: req.timeout_ms },
        ),
        "Count",
      );
      return { count: reply.count };
    }

    case "mutation": {
      await activeView.call(
        { cmd: "CreateLabel", name: req.name, color: null, account_id: null },
        { timeoutMs: req.timeout_ms },
      );
      return { created: true };
    }

    case "cancel_read": {
      const controller = new AbortController();
      setTimeout(() => controller.abort(), req.cancel_after_ms ?? 80);
      await activeView.call(
        { cmd: "Count", query: "is:inbox", account_id: null },
        { signal: controller.signal, retry: false },
      );
      return { completed: true };
    }

    case "read_mail_roundtrip": {
      const accounts = expectReply(await activeView.call({ cmd: "ListAccounts" }), "Accounts");
      const threads = expectReply(
        await activeView.call({
          cmd: "ListThreads",
          account_id: null,
          label_id: null,
          limit: 20,
          offset: 0,
        }),
        "Threads",
      );
      const firstThread = threads.threads[0];
      const threadDetail = expectReply(
        await activeView.call({ cmd: "GetThread", thread_id: firstThread.id }),
        "Thread",
      );
      const sampleMessageId = threadDetail.messages[0].id;
      const bodyReply = expectReply(
        await activeView.call({ cmd: "GetBody", message_id: sampleMessageId }),
        "Body",
      );
      const bodyText = bodyReply.body.text_plain || bodyReply.body.text_html || "";

      const searchReply = expectReply(
        await activeView.call({
          cmd: "Search",
          query: "is:inbox",
          limit: 10,
          offset: 0,
          account_id: null,
          mode: null,
          sort: null,
          explain: false,
        }),
        "SearchResults",
      );

      let attachmentMessageId = null;
      let attachmentId = null;
      const attSearch = expectReply(
        await activeView.call({
          cmd: "Search",
          query: "has:attachment",
          limit: 10,
          offset: 0,
          account_id: null,
          mode: null,
          sort: null,
          explain: false,
        }),
        "SearchResults",
      );
      for (const hit of attSearch.results) {
        const b = expectReply(
          await activeView.call({ cmd: "GetBody", message_id: hit.message_id }),
          "Body",
        );
        const firstAtt = b.body.attachments?.[0];
        if (firstAtt?.id) {
          attachmentMessageId = hit.message_id;
          attachmentId = firstAtt.id;
          break;
        }
      }

      return {
        accounts: accounts.accounts.length,
        threads: threads.threads.length,
        body_len: bodyText.length,
        search_hits: searchReply.results.length,
        sample_message_id: sampleMessageId,
        attachment_message_id: attachmentMessageId,
        attachment_id: attachmentId,
      };
    }

    case "archive_workflow": {
      const reviewed = await activeView.previewArchive({ messageIds: [req.message_id] });
      const submitted = await activeView.submitArchive(reviewed);
      const settled = await activeView.waitForArchive(submitted.identity, { pollIntervalMs: 25 });
      return {
        accepted: settled.accepted,
        running: Boolean(settled.running),
        completed: settled.items.every((item) => item.state === "completed"),
        operation_id: settled.identity.operation_id,
      };
    }

    case "download_attachment": {
      const downloaded = await activeView.downloadAttachment({
        messageId: req.message_id,
        attachmentId: req.attachment_id,
      });
      return {
        filename: downloaded.filename,
        length_bytes: downloaded.lengthBytes,
        sha256: downloaded.sha256,
      };
    }

    case "collect_events": {
      const events = [];
      let sawReconnect = false;
      let sawLagOrReset = false;
      let sawUnknown = false;
      let connectedCount = 0;

      const controller = new AbortController();
      const timer = setTimeout(() => controller.abort(), req.timeout_ms ?? 8_000);

      try {
        const sub = activeView.subscribeEvents({
          signal: controller.signal,
          minBackoffMs: 25,
          maxBackoffMs: 100,
          onConnected() {
            connectedCount += 1;
            if (connectedCount >= 2) sawReconnect = true;
          },
          onEvent(event) {
            if (event.type === "EventsLagged") sawLagOrReset = true;
            if (event.type === "Unknown") sawUnknown = true;
            events.push({
              type: event.type,
              raw_event: event.type === "Unknown" ? event.event : undefined,
            });
            if (event.type === req.until_event) {
              sub.close();
            }
          },
        });
        await activeView.call({ cmd: "Ping" });
        await sub.done;
      } finally {
        clearTimeout(timer);
      }

      return {
        events,
        saw_reconnect: sawReconnect,
        saw_lag_or_reset: sawLagOrReset,
        saw_unknown: sawUnknown,
      };
    }

    case "disconnect":
    case "teardown":
      if (client) {
        await client.close();
        client = null;
        activeView = null;
      }
      return { ok: true };

    default:
      throw new Error(`Unsupported op: ${req.op}`);
  }
}

const rl = createInterface({ input: process.stdin, crlfDelay: Infinity });
for await (const line of rl) {
  const trimmed = line.trim();
  if (!trimmed) continue;
  let req;
  try {
    req = JSON.parse(trimmed);
  } catch (error) {
    process.stdout.write(
      `${JSON.stringify({ ok: false, error: String(error), error_code: "invalid_json" })}\n`,
    );
    continue;
  }
  try {
    const result = await handle(req);
    process.stdout.write(`${JSON.stringify({ ok: true, result })}\n`);
    if (req.op === "teardown") break;
  } catch (error) {
    process.stdout.write(
      `${JSON.stringify({
        ok: false,
        error: error instanceof Error ? error.message : String(error),
        error_code: classifyError(error),
      })}\n`,
    );
  }
}
