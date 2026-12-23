#!/usr/bin/env node
import { createInterface } from "node:readline";

import {
  createMxrClient,
  isAbortError,
  isBridgeNetworkError,
  isBridgeRequestError,
  isBridgeTimeoutError,
  isBridgeUnauthorizedError,
  isMxrConnectionError,
  isProtocolMismatchError,
  isWorkspaceConflictError,
} from "../../typescript/dist/index.js";
import { connectMxr } from "../../typescript/dist/node.js";

function classifyError(error) {
  if (isAbortError(error)) return "cancelled";
  if (isProtocolMismatchError(error)) return "protocol_mismatch";
  if (isMxrConnectionError(error)) {
    if (error.code === "selection_changed") return "selection_changed";
    if (error.code === "remote_incompatible") return "protocol_mismatch";
    if (error.code === "unauthorized") return "unauthorized";
    return error.code;
  }
  if (isWorkspaceConflictError(error)) return "workspace_conflict";
  if (isBridgeUnauthorizedError(error)) return "unauthorized";
  if (isBridgeTimeoutError(error)) return "timeout";
  if (isBridgeRequestError(error)) {
    if (error.status === 409 && error.code === "workspace_conflict") return "workspace_conflict";
    return error.code || `http_${error.status}`;
  }
  if (isBridgeNetworkError(error)) return "network_error";
  return "unknown";
}

let client = null;
let connection = null;
let lastConnectOpts = null;

async function handle(req) {
  switch (req.op) {
    case "capabilities":
      return {
        name: "mxr-sdk-ts-http",
        version: "0.1.7",
        language: "typescript",
        transports: ["http"],
        features: {
          selection_discovery: true,
          own_host_selection: true,
          token_refresh: true,
          cancellation: true,
          live_events: true,
          archive_workflow: true,
          attachments: true,
        },
      };

    case "connect": {
      client = null;
      connection = null;
      lastConnectOpts = req;
      const retry =
        req.max_retries !== undefined
          ? { maxRetries: req.max_retries, initialDelayMs: 10, maxDelayMs: 50, jitterRatio: 0 }
          : { maxRetries: 2, initialDelayMs: 10, maxDelayMs: 50, jitterRatio: 0 };

      if (req.use_discovery) {
        connection = await connectMxr({
          configDir: req.config_dir,
          env: {},
          timeoutMs: req.timeout_ms ?? 10_000,
          retry,
        });
        client = connection.client;
        if (req.check_protocol) {
          await client.checkProtocol();
        }
        return {
          connected: true,
          kind: connection.kind,
          own_host: connection.ownHost,
          workspace: connection.workspace,
          protocol_version: null,
        };
      }

      client = createMxrClient({
        baseUrl: req.bridge_url,
        token: req.token,
        autoLocalToken: req.auto_local_token ?? !req.token,
        workspace: req.workspace,
        workspaceMode: req.workspace ? "all" : "mutations",
        enforceWorkspace: Boolean(req.workspace),
        timeoutMs: req.timeout_ms ?? 10_000,
        retry,
      });

      let protocolVersion = null;
      if (req.check_protocol) {
        const health = await client.checkProtocol();
        protocolVersion = health.protocol_version;
      }
      return {
        connected: true,
        kind: "local",
        own_host: false,
        workspace: req.workspace ?? null,
        protocol_version: protocolVersion,
      };
    }

    case "pin_workspace": {
      client = createMxrClient({
        baseUrl: lastConnectOpts?.bridge_url ?? client?.baseUrl,
        token: lastConnectOpts?.token,
        autoLocalToken: lastConnectOpts?.auto_local_token ?? !lastConnectOpts?.token,
        workspace: req.workspace,
        workspaceMode: "all",
        enforceWorkspace: true,
        timeoutMs: lastConnectOpts?.timeout_ms ?? 10_000,
        retry: { maxRetries: 0 },
      });
      return { pinned: true };
    }

    case "status": {
      const status = await client.get("/api/v1/admin/status");
      return {
        ok: true,
        protocol_version: status?.protocol_version ?? null,
      };
    }

    case "safe_read": {
      const reply = await client.get("/api/v1/mail/count", {
        params: { query: { query: "is:inbox" } },
        timeoutMs: req.timeout_ms,
      });
      return { count: reply.count };
    }

    case "concurrent_reads": {
      const total = req.count ?? 6;
      const results = await Promise.all(
        Array.from({ length: total }, () =>
          client.get("/api/v1/mail/count", { params: { query: { query: "is:inbox" } } }),
        ),
      );
      return { succeeded: results.length };
    }

    case "mutation": {
      await client.post("/api/v1/mail/labels/create", {
        body: { name: req.name },
        timeoutMs: req.timeout_ms,
      });
      return { created: true };
    }

    case "cancel_read": {
      const controller = new AbortController();
      setTimeout(() => controller.abort(), req.cancel_after_ms ?? 80);
      await client.get("/api/v1/mail/count", {
        params: { query: { query: "is:inbox" } },
        signal: controller.signal,
        retry: false,
      });
      return { completed: true };
    }

    case "read_mail_roundtrip": {
      const accountsReply = await client.get("/api/v1/platform/accounts");
      const searchReply = await client.get("/api/v1/mail/search", {
        params: { query: { q: "is:inbox", limit: 20 } },
      });
      const rows = (searchReply.groups ?? []).flatMap((group) => group.rows ?? []);
      const firstRow = rows[0];
      const threadDetail = await client.get("/api/v1/mail/threads/{thread_id}", {
        params: { path: { thread_id: firstRow.thread_id } },
      });
      const sampleMessageId = threadDetail.messages?.[0]?.id ?? firstRow.id;
      const bodyReply = await client.get("/api/v1/mail/messages/{message_id}/body", {
        params: { path: { message_id: sampleMessageId } },
      });
      const bodyText = bodyReply.body?.text_plain || bodyReply.body?.text_html || "";

      let attachmentMessageId = null;
      let attachmentId = null;
      const attSearch = await client.get("/api/v1/mail/search", {
        params: { query: { q: "has:attachment", limit: 10 } },
      });
      for (const group of attSearch.groups ?? []) {
        for (const row of group.rows ?? []) {
          const msgId = row.id;
          if (!msgId) continue;
          const b = await client.get("/api/v1/mail/messages/{message_id}/body", {
            params: { path: { message_id: msgId } },
          });
          const firstAtt = b.body?.attachments?.[0];
          if (firstAtt?.id) {
            attachmentMessageId = msgId;
            attachmentId = firstAtt.id;
            break;
          }
        }
        if (attachmentId) break;
      }

      return {
        accounts: accountsReply.accounts?.length ?? 0,
        threads: rows.length,
        body_len: bodyText.length,
        search_hits: rows.length,
        sample_message_id: sampleMessageId,
        attachment_message_id: attachmentMessageId,
        attachment_id: attachmentId,
      };
    }

    case "archive_workflow": {
      const reviewed = await client.previewArchive({ messageIds: [req.message_id] });
      const submitted = await client.submitArchive(reviewed);
      const settled = await client.waitForArchive(submitted.identity, { pollIntervalMs: 25 });
      return {
        accepted: settled.accepted,
        running: Boolean(settled.running),
        completed: settled.items.every((item) => item.state === "completed"),
        operation_id: settled.identity.operation_id,
      };
    }

    case "download_attachment": {
      const downloaded = await client.downloadAttachment({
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
      let connections = 0;

      const controller = new AbortController();
      const timer = setTimeout(() => controller.abort(), req.timeout_ms ?? 5_000);

      try {
        const sub = client.subscribeEvents({
          signal: controller.signal,
          minBackoffMs: 20,
          maxBackoffMs: 100,
          jitterRatio: 0,
          onConnected() {
            connections += 1;
            if (connections >= 2) sawReconnect = true;
          },
          onReset() {
            sawLagOrReset = true;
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
      client = null;
      connection = null;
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
