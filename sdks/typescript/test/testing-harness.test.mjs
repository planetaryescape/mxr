import assert from "node:assert/strict";
import { test } from "node:test";

import { isBridgeRequestError, isWorkspaceConflictError } from "../dist/index.js";
import { createFakeMxrBridge } from "../dist/testing.js";

test("createFakeMxrBridge supports manual nextRequest scripting, token rotation, and workspace conflicts", async () => {
  const bridge = createFakeMxrBridge({
    token: "tok-1",
    workspace: { workspace_id: "ws-a", recovery_generation: "gen-1" },
  });

  const pending = bridge.client.get("/api/v1/mail/count", {
    params: { query: { query: "is:unread" } },
  });
  const call = await bridge.nextRequest();
  assert.equal(call.request.method, "GET");
  assert.equal(call.request.path, "/api/v1/mail/count");
  assert.equal(call.request.query.get("query"), "is:unread");
  call.reply({ count: 7 });

  const count = await pending;
  assert.equal(count.count, 7);

  bridge.rotateToken("tok-2");
  bridge.once("GET", "/api/v1/mail/count", () => ({ count: 9 }));
  const afterRotation = await bridge.client.get("/api/v1/mail/count", {
    params: { query: { query: "is:unread" } },
  });
  assert.equal(afterRotation.count, 9);

  bridge.setWorkspace({ workspace_id: "ws-b", recovery_generation: "gen-2" });
  await assert.rejects(
    bridge.client.post("/api/v1/mail/labels/create", { body: { name: "test" } }),
    (err) => isBridgeRequestError(err) && err.status === 409 && err.code === "workspace_conflict",
  );
  bridge.close();
});

test("createFakeMxrBridge streams live SSE events, resets, reconnects, and unknown future variants", async () => {
  const bridge = createFakeMxrBridge();
  const received = [];
  const resets = [];
  let connectedCount = 0;

  const sub = bridge.client.subscribeEvents({
    minBackoffMs: 10,
    jitterRatio: 0,
    onConnected() {
      connectedCount += 1;
      if (connectedCount === 1) {
        bridge.emit({ type: "SyncCompleted", account_id: "acc-1", messages_synced: 2 });
        bridge.dropStreams();
      } else if (connectedCount === 2) {
        bridge.emitReset({ cursor: "test:99", reason: "lagged" });
        bridge.emit({ event: "FutureEvent2099", extra: true });
        bridge.emit({ type: "ContactsRefreshed" });
      }
    },
    onReset(reset) {
      resets.push(reset);
    },
    onEvent(event) {
      received.push(event);
      if (event.type === "ContactsRefreshed") {
        sub.close();
      }
    },
  });

  await sub.done;

  assert.equal(connectedCount, 2);
  assert.deepEqual(resets, [{ cursor: "test:99", reason: "lagged" }]);
  assert.equal(received[0].type, "SyncCompleted");
  assert.equal(received[1].type, "EventsLagged");
  assert.equal(received[2].type, "Unknown");
  assert.equal(received[2].event, "FutureEvent2099");
  assert.equal(received[3].type, "ContactsRefreshed");

  const strictBridge = createFakeMxrBridge({
    workspace: { workspace_id: "ws-1", recovery_generation: "gen-1" },
    clientOptions: { enforceWorkspace: true, workspaceMode: "all" },
  });
  strictBridge.once("GET", "/api/v1/admin/status", () => ({
    status: 200,
    headers: {
      "x-mxr-workspace": JSON.stringify({ workspace_id: "ws-other", recovery_generation: "gen-9" }),
    },
    body: { ok: true },
  }));
  await assert.rejects(strictBridge.client.get("/api/v1/admin/status"), isWorkspaceConflictError);

  bridge.close();
  strictBridge.close();
});
