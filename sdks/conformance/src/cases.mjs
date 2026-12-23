import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { cpSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { DriverProcess } from "./driver.mjs";
import { startHttpFaultProxy } from "./http-proxy.mjs";
import { startIpcFaultProxy } from "./ipc-proxy.mjs";

export const TEST_CATALOG = [
  {
    id: "discovery.local_connect",
    category: "discovery",
    title: "Discover local daemon from profile config dir and complete status check",
    transports: ["http", "ipc"],
    requiredFeature: "selection_discovery",
  },
  {
    id: "discovery.own_host_selection",
    category: "discovery",
    title: "Select local own-host daemon when paired remote matches local workspace",
    transports: ["http", "ipc"],
    requiredFeature: "own_host_selection",
  },
  {
    id: "discovery.selection_changed",
    category: "discovery",
    title: "Reject calls with selection_changed after client-connection.json changes",
    transports: ["http", "ipc"],
    requiredFeature: "selection_discovery",
  },
  {
    id: "protocol.compatible_accepted",
    category: "protocol",
    title: "Accept daemon reporting compatible protocol version",
    transports: ["http", "ipc"],
  },
  {
    id: "protocol.mismatch_rejected",
    category: "protocol",
    title: "Reject incompatible protocol version from fault-injecting proxy",
    transports: ["http", "ipc"],
  },
  {
    id: "workspace.pin_and_conflict",
    category: "workspace",
    title: "Pin workspace identity and reject workspace mismatch with workspace_conflict",
    transports: ["http", "ipc"],
  },
  {
    id: "retry.safe_read_retries_transient",
    category: "retry",
    title: "Retry safe read on transient failure and succeed",
    transports: ["http", "ipc"],
  },
  {
    id: "retry.mutation_never_retries",
    category: "retry",
    title: "Never retry a mutation after transient failure",
    transports: ["http", "ipc"],
  },
  {
    id: "auth.http_401_refresh_dedup",
    category: "auth",
    title: "Deduplicate concurrent HTTP 401 token refreshes after bearer rotation",
    transports: ["http"],
    requiredFeature: "token_refresh",
  },
  {
    id: "timeout.request_timeout_enforced",
    category: "timeout",
    title: "Enforce per-request timeout on stalled peer and recover for next call",
    transports: ["http", "ipc"],
  },
  {
    id: "timeout.request_cancellation",
    category: "timeout",
    title: "Cancel an in-flight stalled request cleanly",
    transports: ["http", "ipc"],
    requiredFeature: "cancellation",
  },
  {
    id: "events.live_reconnect_lag_unknown",
    category: "events",
    title: "Deliver live events, reconnect after drop, surface lag/resync, and tolerate unknown variants",
    transports: ["http", "ipc"],
    requiredFeature: "live_events",
  },
  {
    id: "roundtrip.mail_read_and_search",
    category: "roundtrip",
    title: "Read status, accounts, threads, message body, and search against real mxr daemon",
    transports: ["http", "ipc"],
  },
  {
    id: "roundtrip.label_and_archive_workflow",
    category: "roundtrip",
    title: "Create label and run archive preview, submit, and wait workflow against real mxr daemon",
    transports: ["http", "ipc"],
    requiredFeature: "archive_workflow",
  },
  {
    id: "roundtrip.attachment_download",
    category: "roundtrip",
    title: "Download and SHA-256 verify a real attachment from the mxr daemon",
    transports: ["http", "ipc"],
    requiredFeature: "attachments",
  },
];

function makeSelectionProfile(daemon, selection) {
  const dir = join(
    tmpdir(),
    `mxr-sel-prof-${process.pid}-${Date.now()}-${Math.random().toString(16).slice(2, 8)}`,
  );
  mkdirSync(dir, { recursive: true });
  cpSync(join(daemon.configDir, "bridge-port"), join(dir, "bridge-port"));
  cpSync(join(daemon.configDir, "bridge-token"), join(dir, "bridge-token"));
  if (selection !== undefined) {
    writeFileSync(join(dir, "client-connection.json"), JSON.stringify(selection), { mode: 0o600 });
  }
  return {
    dir,
    cleanup: () => rmSync(dir, { recursive: true, force: true }),
  };
}

function connectArgsForDaemon(transport, daemon, overrides = {}) {
  if (transport === "http") {
    return {
      op: "connect",
      transport: "http",
      bridge_url: daemon.bridgeUrl,
      token: daemon.token,
      check_protocol: true,
      ...overrides,
    };
  }
  return {
    op: "connect",
    transport: "ipc",
    socket_path: daemon.socketPath,
    check_protocol: true,
    ...overrides,
  };
}

async function withDriver(driverCmd, env, run) {
  const driver = new DriverProcess(driverCmd, { env });
  try {
    return await run(driver);
  } finally {
    await driver.teardown();
  }
}

export async function runCase(caseId, transport, daemon, driverCmd) {
  switch (caseId) {
    case "discovery.local_connect": {
      const profile = makeSelectionProfile(daemon, {
        generation: 0,
        selected: null,
        pending_pairing: null,
        cleanup: [],
      });
      try {
        const env = {
          MXR_CONFIG_DIR: profile.dir,
          MXR_SOCKET_PATH: daemon.socketPath,
          MXR_DATA_DIR: daemon.dataDir,
          MXR_DAEMON_AUTOSTART: "off",
        };
        await withDriver(driverCmd, env, async (driver) => {
          const info = await driver.call({
            op: "connect",
            transport,
            config_dir: profile.dir,
            use_discovery: true,
          });
          assert.equal(info.connected, true);
          assert.equal(info.kind, "local");
          const status = await driver.call({ op: "status" });
          assert.equal(status.ok, true);
        });
      } finally {
        profile.cleanup();
      }
      return;
    }

    case "discovery.own_host_selection": {
      const profile = makeSelectionProfile(daemon, {
        generation: 1,
        selected: {
          origin: "https://unreachable-own-host.example.test",
          client_id: "conformance-client",
          host_id: "host-own-1",
          workspace_id: daemon.workspace.workspace_id,
          recovery_generation: daemon.workspace.recovery_generation,
          capabilities: ["mail_read", "mail_send"],
          mail_secret: "a".repeat(64),
          cleanup_secret: "c".repeat(64),
        },
        pending_pairing: null,
        cleanup: [],
      });
      try {
        const env = {
          MXR_CONFIG_DIR: profile.dir,
          MXR_SOCKET_PATH: daemon.socketPath,
          MXR_DATA_DIR: daemon.dataDir,
          MXR_DAEMON_AUTOSTART: "off",
        };
        await withDriver(driverCmd, env, async (driver) => {
          const info = await driver.call({
            op: "connect",
            transport,
            config_dir: profile.dir,
            use_discovery: true,
          });
          assert.equal(info.connected, true);
          assert.equal(info.kind, "local");
          assert.equal(info.own_host, true);
          const status = await driver.call({ op: "status" });
          assert.equal(status.ok, true);
        });
      } finally {
        profile.cleanup();
      }
      return;
    }

    case "discovery.selection_changed": {
      const profile = makeSelectionProfile(daemon, {
        generation: 1,
        selected: null,
        pending_pairing: null,
        cleanup: [],
      });
      try {
        const env = {
          MXR_CONFIG_DIR: profile.dir,
          MXR_SOCKET_PATH: daemon.socketPath,
          MXR_DATA_DIR: daemon.dataDir,
          MXR_DAEMON_AUTOSTART: "off",
        };
        await withDriver(driverCmd, env, async (driver) => {
          const info = await driver.call({
            op: "connect",
            transport,
            config_dir: profile.dir,
            use_discovery: true,
          });
          assert.equal(info.connected, true);

          writeFileSync(
            join(profile.dir, "client-connection.json"),
            JSON.stringify({
              generation: 2,
              selected: {
                origin: "https://switched-host.example.test",
                client_id: "other-client",
                host_id: "host-2",
                workspace_id: "ws-other",
                recovery_generation: "gen-other",
                capabilities: ["mail_read"],
                mail_secret: "b".repeat(64),
                cleanup_secret: "d".repeat(64),
              },
              pending_pairing: null,
              cleanup: [],
            }),
            { mode: 0o600 },
          );

          const res = await driver.send({ op: "status" });
          assert.equal(res.ok, false, "expected status call to fail after selection changed");
          assert.equal(
            res.error_code,
            "selection_changed",
            `expected selection_changed, got ${res.error_code}: ${res.error}`,
          );
        });
      } finally {
        profile.cleanup();
      }
      return;
    }

    case "protocol.compatible_accepted": {
      await withDriver(driverCmd, {}, async (driver) => {
        const info = await driver.call(connectArgsForDaemon(transport, daemon));
        assert.equal(info.connected, true);
        const status = await driver.call({ op: "status" });
        assert.equal(status.ok, true);
      });
      return;
    }

    case "protocol.mismatch_rejected": {
      if (transport === "http") {
        const proxy = await startHttpFaultProxy(daemon.bridgeUrl, daemon.token, {
          protocolOverride: { protocol_version: 1, min_protocol_version: 1 },
        });
        try {
          await withDriver(driverCmd, {}, async (driver) => {
            const res = await driver.send({
              op: "connect",
              transport: "http",
              bridge_url: proxy.baseUrl,
              token: daemon.token,
              check_protocol: true,
            });
            assert.equal(res.ok, false, "expected protocol mismatch to reject");
            assert.equal(
              res.error_code,
              "protocol_mismatch",
              `expected protocol_mismatch, got ${res.error_code}: ${res.error}`,
            );
          });
        } finally {
          await proxy.close();
        }
      } else {
        const proxy = await startIpcFaultProxy(daemon.socketPath, {
          protocolOverride: 1,
        });
        try {
          await withDriver(driverCmd, {}, async (driver) => {
            const res = await driver.send({
              op: "connect",
              transport: "ipc",
              socket_path: proxy.socketPath,
              check_protocol: true,
            });
            assert.equal(res.ok, false, "expected protocol mismatch to reject");
            assert.equal(
              res.error_code,
              "protocol_mismatch",
              `expected protocol_mismatch, got ${res.error_code}: ${res.error}`,
            );
          });
        } finally {
          await proxy.close();
        }
      }
      return;
    }

    case "workspace.pin_and_conflict": {
      const differentWorkspace = {
        workspace_id: "ws-mismatched-conformance",
        recovery_generation: "gen-mismatched-conformance",
      };
      if (transport === "http") {
        const proxy = await startHttpFaultProxy(daemon.bridgeUrl, daemon.token, {});
        try {
          await withDriver(driverCmd, {}, async (driver) => {
            await driver.call({
              op: "connect",
              transport: "http",
              bridge_url: proxy.baseUrl,
              token: daemon.token,
              workspace: daemon.workspace,
            });
            await driver.call({ op: "pin_workspace", workspace: differentWorkspace });
            proxy.state.forceWorkspaceConflict = true;
            const res = await driver.send({ op: "safe_read" });
            assert.equal(res.ok, false, "expected workspace_conflict error");
            assert.equal(
              res.error_code,
              "workspace_conflict",
              `expected workspace_conflict, got ${res.error_code}: ${res.error}`,
            );
          });
        } finally {
          await proxy.close();
        }
      } else {
        const proxy = await startIpcFaultProxy(daemon.socketPath, {});
        try {
          await withDriver(driverCmd, {}, async (driver) => {
            await driver.call({
              op: "connect",
              transport: "ipc",
              socket_path: proxy.socketPath,
            });
            await driver.call({ op: "pin_workspace", workspace: differentWorkspace });
            const res = await driver.send({ op: "safe_read" });
            assert.equal(res.ok, false, "expected workspace_conflict error");
            assert.equal(
              res.error_code,
              "workspace_conflict",
              `expected workspace_conflict, got ${res.error_code}: ${res.error}`,
            );
          });
        } finally {
          await proxy.close();
        }
      }
      return;
    }

    case "retry.safe_read_retries_transient": {
      if (transport === "http") {
        const proxy = await startHttpFaultProxy(daemon.bridgeUrl, daemon.token, {
          failNextSafeReads: 1,
        });
        try {
          await withDriver(driverCmd, {}, async (driver) => {
            await driver.call({
              op: "connect",
              transport: "http",
              bridge_url: proxy.baseUrl,
              token: daemon.token,
            });
            const res = await driver.call({ op: "safe_read" });
            assert.ok(res !== null && typeof res === "object");
            assert.ok(
              proxy.state.counts.safeReads >= 2,
              `expected >= 2 safe read attempts, saw ${proxy.state.counts.safeReads}`,
            );
          });
        } finally {
          await proxy.close();
        }
      } else {
        const proxy = await startIpcFaultProxy(daemon.socketPath, {
          dropNextSafeReads: 1,
        });
        try {
          await withDriver(driverCmd, {}, async (driver) => {
            await driver.call({
              op: "connect",
              transport: "ipc",
              socket_path: proxy.socketPath,
            });
            const res = await driver.call({ op: "safe_read" });
            assert.ok(res !== null && typeof res === "object");
            assert.ok(
              proxy.state.counts.safeReads >= 2,
              `expected >= 2 safe read attempts, saw ${proxy.state.counts.safeReads}`,
            );
          });
        } finally {
          await proxy.close();
        }
      }
      return;
    }

    case "retry.mutation_never_retries": {
      const labelName = `conf-noretry-${Date.now()}`;
      if (transport === "http") {
        const proxy = await startHttpFaultProxy(daemon.bridgeUrl, daemon.token, {
          failMutations: true,
        });
        try {
          await withDriver(driverCmd, {}, async (driver) => {
            await driver.call({
              op: "connect",
              transport: "http",
              bridge_url: proxy.baseUrl,
              token: daemon.token,
            });
            const res = await driver.send({ op: "mutation", name: labelName });
            assert.equal(res.ok, false, "expected failed mutation to reject");
            assert.equal(
              proxy.state.counts.mutations,
              1,
              `mutation MUST never retry, saw ${proxy.state.counts.mutations} attempts`,
            );
          });
        } finally {
          await proxy.close();
        }
      } else {
        const proxy = await startIpcFaultProxy(daemon.socketPath, {
          dropMutations: true,
        });
        try {
          await withDriver(driverCmd, {}, async (driver) => {
            await driver.call({
              op: "connect",
              transport: "ipc",
              socket_path: proxy.socketPath,
            });
            const res = await driver.send({ op: "mutation", name: labelName });
            assert.equal(res.ok, false, "expected dropped mutation to reject");
            assert.equal(
              proxy.state.counts.mutations,
              1,
              `mutation MUST never retry, saw ${proxy.state.counts.mutations} attempts`,
            );
          });
        } finally {
          await proxy.close();
        }
      }
      return;
    }

    case "auth.http_401_refresh_dedup": {
      const proxy = await startHttpFaultProxy(daemon.bridgeUrl, daemon.token, {
        initialToken: "rot-token-v1",
        tokenEndpointDelayMs: 50,
      });
      try {
        await withDriver(driverCmd, {}, async (driver) => {
          await driver.call({
            op: "connect",
            transport: "http",
            bridge_url: proxy.baseUrl,
            auto_local_token: true,
          });
          await driver.call({ op: "safe_read" });
          assert.equal(proxy.state.counts.tokenRefreshes, 1);

          proxy.state.activeToken = "rot-token-v2";
          const burst = await driver.call({ op: "concurrent_reads", count: 6 });
          assert.equal(burst.succeeded, 6);
          assert.equal(
            proxy.state.counts.tokenRefreshes,
            2,
            `expected exactly 1 deduplicated refresh (2 total), saw ${proxy.state.counts.tokenRefreshes}`,
          );
        });
      } finally {
        await proxy.close();
      }
      return;
    }

    case "timeout.request_timeout_enforced": {
      if (transport === "http") {
        const proxy = await startHttpFaultProxy(daemon.bridgeUrl, daemon.token, {
          stallPaths: ["/api/v1/mail/count"],
        });
        try {
          await withDriver(driverCmd, {}, async (driver) => {
            await driver.call({
              op: "connect",
              transport: "http",
              bridge_url: proxy.baseUrl,
              token: daemon.token,
              timeout_ms: 150,
              max_retries: 0,
            });
            const res = await driver.send({ op: "safe_read", timeout_ms: 150 });
            assert.equal(res.ok, false, "expected stalled request to time out");
            assert.equal(
              res.error_code,
              "timeout",
              `expected timeout, got ${res.error_code}: ${res.error}`,
            );
            proxy.state.stallPaths.clear();
            const recovered = await driver.call({ op: "status" });
            assert.equal(recovered.ok, true);
          });
        } finally {
          await proxy.close();
        }
      } else {
        const proxy = await startIpcFaultProxy(daemon.socketPath, {
          stallCommands: ["Count"],
        });
        try {
          await withDriver(driverCmd, {}, async (driver) => {
            await driver.call({
              op: "connect",
              transport: "ipc",
              socket_path: proxy.socketPath,
              timeout_ms: 200,
            });
            const res = await driver.send({ op: "safe_read", timeout_ms: 200 });
            assert.equal(res.ok, false, "expected stalled IPC request to time out");
            assert.equal(
              res.error_code,
              "timeout",
              `expected timeout, got ${res.error_code}: ${res.error}`,
            );
            proxy.state.stallCommands.clear();
            const recovered = await driver.call({ op: "status" });
            assert.equal(recovered.ok, true);
          });
        } finally {
          await proxy.close();
        }
      }
      return;
    }

    case "timeout.request_cancellation": {
      if (transport === "http") {
        const proxy = await startHttpFaultProxy(daemon.bridgeUrl, daemon.token, {
          stallPaths: ["/api/v1/mail/count"],
        });
        try {
          await withDriver(driverCmd, {}, async (driver) => {
            await driver.call({
              op: "connect",
              transport: "http",
              bridge_url: proxy.baseUrl,
              token: daemon.token,
              timeout_ms: 10_000,
            });
            const res = await driver.send({ op: "cancel_read", cancel_after_ms: 80 });
            assert.equal(res.ok, false);
            assert.equal(
              res.error_code,
              "cancelled",
              `expected cancelled, got ${res.error_code}: ${res.error}`,
            );
          });
        } finally {
          await proxy.close();
        }
      } else {
        const proxy = await startIpcFaultProxy(daemon.socketPath, {
          stallCommands: ["Count"],
        });
        try {
          await withDriver(driverCmd, {}, async (driver) => {
            await driver.call({
              op: "connect",
              transport: "ipc",
              socket_path: proxy.socketPath,
              timeout_ms: 10_000,
            });
            const res = await driver.send({ op: "cancel_read", cancel_after_ms: 80 });
            assert.equal(res.ok, false);
            assert.equal(
              res.error_code,
              "cancelled",
              `expected cancelled, got ${res.error_code}: ${res.error}`,
            );
          });
        } finally {
          await proxy.close();
        }
      }
      return;
    }

    case "events.live_reconnect_lag_unknown": {
      if (transport === "http") {
        const proxy = await startHttpFaultProxy(daemon.bridgeUrl, daemon.token, {
          sseScript(connNum, res) {
            if (connNum === 1) {
              res.write(
                'id: conf:1\nevent: daemon\ndata: {"event":"SyncCompleted","account_id":"00000000-0000-0000-0000-000000000001","messages_synced":1}\n\n',
              );
              setTimeout(() => res.destroy(), 30);
            } else {
              res.write(
                'id: conf:5\nevent: reset\ndata: {"cursor":"conf:5","reason":"lagged"}\n\n',
              );
              res.write(
                'id: conf:6\nevent: daemon\ndata: {"event":"FutureConformanceEvent2099","hello":"world"}\n\n',
              );
              res.write(
                'id: conf:7\nevent: daemon\ndata: {"event":"ContactsRefreshed"}\n\n',
              );
            }
          },
        });
        try {
          await withDriver(driverCmd, {}, async (driver) => {
            await driver.call({
              op: "connect",
              transport: "http",
              bridge_url: proxy.baseUrl,
              token: daemon.token,
            });
            const collected = await driver.call({
              op: "collect_events",
              until_event: "ContactsRefreshed",
              timeout_ms: 5_000,
            });
            const types = collected.events.map((e) => e.type);
            assert.ok(types.includes("SyncCompleted"), `missing SyncCompleted in ${JSON.stringify(types)}`);
            assert.ok(types.includes("ContactsRefreshed"), `missing ContactsRefreshed in ${JSON.stringify(types)}`);
            assert.equal(collected.saw_lag_or_reset, true, "expected lag/reset event");
            assert.equal(collected.saw_unknown, true, "expected unknown future event tolerance");
            assert.ok(
              proxy.state.counts.sseConnections >= 2,
              `expected reconnect (>=2 SSE connections), saw ${proxy.state.counts.sseConnections}`,
            );
            assert.equal(proxy.state.seenLastEventIds[1], "conf:1", "expected Last-Event-ID replay on reconnect");
          });
        } finally {
          await proxy.close();
        }
      } else {
        const proxy = await startIpcFaultProxy(daemon.socketPath, {
          eventScript(connNum, sendToClient, drop) {
            if (connNum === 1) {
              sendToClient({
                id: 0,
                source: "daemon",
                payload: {
                  type: "Event",
                  event: "SyncCompleted",
                  account_id: "00000000-0000-0000-0000-000000000001",
                  messages_synced: 1,
                },
              });
              setTimeout(() => drop(), 40);
            } else {
              sendToClient({
                id: 0,
                source: "daemon",
                payload: {
                  type: "Event",
                  event: "EventsLagged",
                  skipped: 3,
                },
              });
              sendToClient({
                id: 0,
                source: "daemon",
                payload: {
                  type: "Event",
                  event: "FutureConformanceEvent2099",
                  hello: "world",
                },
              });
              sendToClient({
                id: 0,
                source: "daemon",
                payload: {
                  type: "Event",
                  event: "ContactsRefreshed",
                },
              });
            }
          },
        });
        try {
          await withDriver(driverCmd, {}, async (driver) => {
            await driver.call({
              op: "connect",
              transport: "ipc",
              socket_path: proxy.socketPath,
            });
            const collected = await driver.call({
              op: "collect_events",
              until_event: "ContactsRefreshed",
              timeout_ms: 8_000,
            });
            const types = collected.events.map((e) => e.type);
            assert.ok(types.includes("SyncCompleted"), `missing SyncCompleted in ${JSON.stringify(types)}`);
            assert.ok(types.includes("ContactsRefreshed"), `missing ContactsRefreshed in ${JSON.stringify(types)}`);
            assert.equal(collected.saw_lag_or_reset, true, "expected EventsLagged");
            assert.equal(collected.saw_unknown, true, "expected unknown future event tolerance");
            assert.ok(
              proxy.state.counts.connections >= 2,
              `expected reconnect (>=2 IPC connections), saw ${proxy.state.counts.connections}`,
            );
          });
        } finally {
          await proxy.close();
        }
      }
      return;
    }

    case "roundtrip.mail_read_and_search": {
      await withDriver(driverCmd, {}, async (driver) => {
        await driver.call(connectArgsForDaemon(transport, daemon));
        const res = await driver.call({ op: "read_mail_roundtrip" });
        assert.ok(res.accounts >= 1, `expected >= 1 account, got ${res.accounts}`);
        assert.ok(res.threads >= 1, `expected >= 1 thread, got ${res.threads}`);
        assert.ok(res.body_len > 0, `expected non-empty message body, got ${res.body_len}`);
        assert.ok(res.search_hits >= 1, `expected >= 1 search hit, got ${res.search_hits}`);
        assert.ok(typeof res.sample_message_id === "string" && res.sample_message_id.length > 0);
      });
      return;
    }

    case "roundtrip.label_and_archive_workflow": {
      await withDriver(driverCmd, {}, async (driver) => {
        await driver.call(connectArgsForDaemon(transport, daemon));
        const label = await driver.call({
          op: "mutation",
          name: `conf-label-${transport}-${Date.now()}`,
        });
        assert.equal(label.created, true);

        const mail = await driver.call({ op: "read_mail_roundtrip" });
        const archived = await driver.call({
          op: "archive_workflow",
          message_id: mail.sample_message_id,
        });
        assert.equal(archived.accepted, true);
        assert.equal(archived.running, false);
        assert.equal(archived.completed, true);
      });
      return;
    }

    case "roundtrip.attachment_download": {
      await withDriver(driverCmd, {}, async (driver) => {
        await driver.call(connectArgsForDaemon(transport, daemon));
        const mail = await driver.call({ op: "read_mail_roundtrip" });
        assert.ok(
          mail.attachment_message_id && mail.attachment_id,
          "real demo daemon mailbox must expose at least one attachment",
        );
        const downloaded = await driver.call({
          op: "download_attachment",
          message_id: mail.attachment_message_id,
          attachment_id: mail.attachment_id,
        });
        const expectedSha = createHash("sha256")
          .update("fake attachment content")
          .digest("hex");
        assert.ok(downloaded.length_bytes > 0, "expected non-empty attachment");
        assert.equal(downloaded.sha256, expectedSha);
      });
      return;
    }

    default:
      throw new Error(`Unknown conformance case: ${caseId}`);
  }
}
