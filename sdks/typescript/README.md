# mxr-sdk

```bash
npm install mxr-sdk
```

Typed TypeScript client for the mxr local HTTP bridge (`mxr-web`). Zero runtime
dependencies. Requires Node `>=20` for `/node` helpers or any modern Fetch
runtime (browsers, Bun, Deno, Node) for the root export.

## Methods

The client exposes typed `get`, `post`, `put`, `patch`, and `del` (for HTTP
`DELETE`) methods, plus `request`, `requestRaw`, `queryKey`, `events`, and
`subscribeEvents`.

## Entrypoints

- `mxr-sdk`: runtime-agnostic client, OpenAPI types
  (`paths`, `components`, `Schemas`, `Reply`, `expectReply`), high-level
  workflows (`downloadAttachment`, `uploadAttachment`, `previewArchive`,
  `submitArchive`, `waitForArchive`, `waitForJob`, `checkBridgeProtocol`),
  typed errors, workspace helpers, and SSE event streaming (`events()` and
  `subscribeEvents()`). Safe for browsers, Bun, Deno, and Node.
- `mxr-sdk/node`: Node helpers. `connectMxr` opens the HTTP bridge for the
  mailbox that mxr uses, on this machine or on a paired host. `connectMxrIpc`
  connects directly to the daemon over 4-byte length-prefixed JSON IPC (Unix
  domain socket, loopback TCP, or paired WSS). `createLocalMxrClient`,
  `discoverLocalBridge` and `resolveLocalBridgeUrlSync` read the local
  `bridge-port` and `bridge-token` files.
- `mxr-sdk/testing`: runtime-agnostic in-process fake bridge
  (`createFakeMxrBridge`) for deterministic unit tests without sockets.
- Focused subpaths for low-level utilities: `mxr-sdk/errors`,
  `mxr-sdk/events`, `mxr-sdk/sse`,
  `mxr-sdk/workspace`, and
  `mxr-sdk/generated`.

## Quick start (Node)

`connectMxr()` opens the mailbox that the mxr CLI uses. That is the paired host
selected with `mxr connect`, or the daemon on this machine if there is none.

```ts
import { connectMxr } from "mxr-sdk/node";

const { client: mxr, kind, workspace } = await connectMxr();
const page = await mxr.get("/api/v1/mail/search", {
  params: { query: { q: 'subject:"Run failed"', limit: 10 } },
});

for (const group of page.groups) {
  for (const row of group.rows) {
    console.log(row.subject, row.snippet);
  }
}
console.log(kind, workspace.workspace_id);
```

The returned `client` sends its workspace with every request. The connection also
has `webUrl`, the address of the web app, and `capabilities`, the permissions of a
paired host.

A connection never moves to another mailbox. If someone selects another one,
requests and event streams fail with the code `selection_changed`. Call
`connectMxr()` again to use the new mailbox.

`connectMxr()` rejects with an `MxrConnectionError`. Its `target` is `"local"` or
`"remote"`, and `cause` holds the bridge error, if there is one.

| `code` | Meaning |
| --- | --- |
| `bridge_port_not_found` | The chosen profile has no valid `bridge-port` file. |
| `invalid_connection_state` | The saved pairing in `client-connection.json` is not valid. |
| `selection_changed` | Another mailbox was selected. |
| `unreachable` | The daemon or host did not answer. |
| `unauthorized` | The token or pairing was rejected. |
| `remote_stopping` | The host is stopping. |
| `remote_mismatch` | The host, workspace or permissions differ from the pairing. |
| `remote_incompatible` | The host's reply is not one this version knows. |
| `remote_http_unavailable` | The host does not serve the HTTP API. |
| `request_failed` | The bridge returned another error. See `cause`. |

### Use only the daemon on this machine

`createLocalMxrClient()` ignores pairings and opens the local daemon. It does not
set a workspace. If the daemon rotates its token after a restart, the client
refreshes the token on `401` and retries the request once.

### Choose a profile

`configDir` ignores every `MXR_*` location variable. `bridgePortPath` ignores
`MXR_BRIDGE_URL`. `MXR_BRIDGE_URL` and an explicit port path open that bridge
directly, so `connectMxr()` then ignores any pairing.

If you choose a profile by path or by instance name and it has no valid port, the
call throws `bridge_port_not_found`. It does not fall back to the default daemon.

## Concrete replies and multi-variant routes (`expectReply`)

Every single-variant bridge route returns its exact concrete response type
directly, with no manual narrowing or casts.

```ts
const { body } = await mxr.get("/api/v1/mail/messages/{message_id}/body", {
  params: { path: { message_id: "msg_123" } },
});
console.log(body.text_plain);
```

For the small set of multi-variant routes (such as `/api/v1/mail/mutations/undo`
or `/api/v1/mail/drafts/{draft_id}/send-stored`), you can switch on `reply.kind`
or call `expectReply(reply, kind)` to narrow at compile time and validate at
runtime:

```ts
import { expectReply } from "mxr-sdk";

const undo = await mxr.post("/api/v1/mail/mutations/undo", {
  body: { mutation_id: "mut_1" },
});
const { result } = expectReply(undo, "MutationResult");
console.log(result.mutation_id);
```

## Binary and raw responses (`parseAs` and `requestRaw`)

Non-JSON routes require an explicit `parseAs` mode (`"bytes"`, `"blob"`,
`"arrayBuffer"`, `"text"`, or `"response"`). Without `parseAs`, a reply that is
not JSON throws an `MxrError` with the code `unexpected_content_type`. Use `requestRaw()` when you need raw status codes such as
`304 Not Modified` or response headers.

```ts
const bytes = await mxr.get("/api/v1/mail/messages/{message_id}/inline-image", {
  params: {
    path: { message_id: "msg_123" },
    query: { source: "cid:logo@example.com" },
  },
  parseAs: "bytes",
});

const rawResponse = await mxr.requestRaw(
  "get",
  "/api/v1/mail/messages/{message_id}/inline-image",
  {
    params: {
      path: { message_id: "msg_123" },
      query: { source: "cid:logo@example.com" },
    },
    headers: { "if-none-match": '"etag-value"' },
  },
);
```

## Live daemon events (`events()` and `subscribeEvents()`)

Every daemon event narrows cleanly on `event.type`. Future daemon events that
the client does not recognize arrive as `{ type: "Unknown", event, raw }`.
Breaking out of `for await` closes the underlying SSE connection immediately.

```ts
const controller = new AbortController();

for await (const event of mxr.events({ signal: controller.signal })) {
  switch (event.type) {
    case "NewMessages":
      console.log("New mail:", event.envelopes.length);
      break;
    case "SyncCompleted":
      console.log("Synced:", event.account_id, event.messages_synced);
      controller.abort();
      break;
    case "EventsLagged":
      console.log("Refetch active views");
      break;
    case "Unknown":
      console.log("Future event:", event.event);
      break;
  }
}
```

Use `subscribeEvents()` for callback-based listeners with `onConnected`,
`onHeartbeat`, `onReset`, and `onError`:

```ts
const subscription = mxr.subscribeEvents({
  onEvent(event) {
    if (event.type === "ThreadGistReady") {
      console.log(event.gist.thread_id);
    }
  },
  onReset({ cursor, reason }) {
    console.log("Stream reset:", cursor, reason);
  },
  onError(error) {
    console.error(error);
  },
});

subscription.close();
await subscription.done;
```

A subscription reconnects by itself. An app that shows the connection state or
survives a page reload can also use these:

- `onStatus({ state, error })` reports `connecting`, `connected`, `reconnecting`
  or `closed`.
- `onCursor(cursor)` gives the replay position. Store it, and pass it back as
  `lastEventId` to receive what you missed.
- `subscription.reconnect()` connects again now. With `{ resume: false }` it also
  forgets the replay position.
- `subscription.pause()` stops reconnection attempts, for example while the daemon
  is known to be down. `subscription.resume()` allows them again.

If a daemon answers 404 or 405 to the event stream, the client uses the
`/api/v1/events` WebSocket. A WebSocket has no replay. Runtimes without a global
`WebSocket` can pass one as `createMxrClient({ WebSocket })`.

## TanStack Query keys (`queryKey`)

`mxr.queryKey(path)` returns a 2-element tuple `["mxr", path]` for prefix
invalidation. `mxr.queryKey(path, params)` returns a 3-element tuple
`["mxr", path, params]` for exact queries.

```ts
const prefixKey = mxr.queryKey("/api/v1/mail/search");
const exactKey = mxr.queryKey("/api/v1/mail/search", {
  query: { q: "is:unread" },
});
```

## Error handling and catch order

All SDK errors extend `MxrError`. `BridgeUnauthorizedError` extends
`BridgeRequestError`, so check unauthorized errors before general HTTP request
errors.

- `isBridgeUnauthorizedError(error)`: HTTP 401 after token refresh failed.
- `isMxrConnectionError(error)`: `connectMxr()` could not open the connection, or its
  selection changed.
- `isWorkspaceConflictError(error)`: the open mailbox is not the one the call was
  made for, with a workspace tracker or `enforceWorkspace`.
- `isBridgeRequestError(error)`: other non-2xx HTTP responses (`status`, `code`,
  `details`, `retryAfterMs`, `requestId`, `workspace`).
- `isBridgeTimeoutError(error)`: `timeoutMs`, `expiresAt` or `sendBefore` expired.
- `isBridgeNetworkError(error)`: connection or transport failure.
- `isBridgeUnavailableError(error)`: the daemon could not be reached. This covers a
  network failure, a bridge without its daemon, and a 5xx page from a proxy. It is
  `false` when the daemon answered and refused the request.
- `isAbortError(error)`: caller aborted via `AbortSignal`.

```ts
import {
  isAbortError,
  isBridgeRequestError,
  isBridgeTimeoutError,
  isBridgeUnauthorizedError,
  isWorkspaceConflictError,
} from "mxr-sdk";

try {
  await mxr.post("/api/v1/mail/mutations/archive", {
    body: { message_ids: ["msg_1"] },
    timeoutMs: 5_000,
  });
} catch (error) {
  if (isBridgeUnauthorizedError(error)) {
    console.error("Re-authenticate:", error.code);
  } else if (isWorkspaceConflictError(error)) {
    console.error("Workspace changed:", error.expected, error.actual);
  } else if (isBridgeTimeoutError(error)) {
    console.error("Timed out after", error.timeoutMs, "ms");
  } else if (isAbortError(error)) {
    console.log("Cancelled by caller");
  } else if (isBridgeRequestError(error)) {
    console.error(error.status, error.code, error.message);
  } else {
    throw error;
  }
}
```

## Retries, timeouts, and cancellation

- `GET` and `HEAD` requests retry up to 2 times on `408`, `429`, `500`, `502`,
  `503`, `504`, network errors, or timeouts, honoring `Retry-After`.
- `POST`, `PUT`, `PATCH`, and `DELETE` requests never retry automatically unless
  you pass `retry: true` or a `RetryOptions` object on the call.
- Pass `timeoutMs` for a per-attempt timeout that includes the response body, `expiresAt` (epoch ms) for an
  absolute deadline across retries, and `signal` for caller cancellation.
- Pass `sendBefore` (epoch ms) when an action must not start late, such as an undo
  window. The client does not send after that time, but a request that it already
  sent can finish.
- Pass `mapError` to `createMxrClient()` to turn client errors into your app's own.
  A caller's own abort is never mapped.

## High-level workflows

The client exposes verified helpers for multi-step daemon operations, also exported as standalone functions from `mxr-sdk`:

```ts
const file = await mxr.downloadAttachment({ messageId: "msg_1", attachmentId: "att_1" });
const uploaded = await mxr.uploadAttachment({
  draftId: "draft_1",
  draftPath: "/path/to/draft.md",
  accountId: "acc_1",
  filename: "notes.txt",
  mimeType: "text/plain",
  bytes: new TextEncoder().encode("hello"),
});

const reviewed = await mxr.previewArchive({ messageIds: ["msg_1"] });
const submitted = await mxr.submitArchive(reviewed);
const settled = await mxr.waitForArchive(submitted.identity);
const job = await mxr.waitForJob("job_1");
```

List the invites, bookings and appointments found in mail, and export one as an `.ics` file:

```ts
import { exportCalendarIcs, listCalendarEvents } from "mxr-sdk";

const events = await listCalendarEvents(mxr, { limit: 20, sinceUtc: Math.floor(Date.now() / 1000) });
const dated = events.find((event) => event.starts_at_utc != null);
if (dated) {
  const { ics, filename } = await exportCalendarIcs(mxr, dated.message_id);
}
```

## Direct daemon IPC (`mxr-sdk/node`)

Node CLI and backend tools can talk directly to the daemon over 4-byte length-prefixed JSON IPC frames (Unix domain socket, loopback TCP, or paired `wss://`) without going through the HTTP bridge:

```ts
import { connectMxrIpc } from "mxr-sdk/node";

const ipc = await connectMxrIpc({ localReadsOnly: true });
const status = await ipc.call({ cmd: "GetStatus" });
console.log(status.kind, ipc.protocolVersion);
await ipc.close();
```

## Testing without a daemon (`mxr-sdk/testing`)

Import `createFakeMxrBridge` from `mxr-sdk/testing` to test apps in memory with scripted routes, manual call queues, live SSE event injection, token rotation, and workspace conflicts:

```ts
import { createFakeMxrBridge } from "mxr-sdk/testing";

const bridge = createFakeMxrBridge();
bridge.once("GET", "/api/v1/mail/count", () => ({ count: 3 }));
const reply = await bridge.client.get("/api/v1/mail/count", {
  params: { query: { query: "is:unread" } },
});
console.log(reply.count);
bridge.close();
```

## Browser setup, hooks, and workspace pinning

```ts
import { createMxrClient } from "mxr-sdk";

const mxr = createMxrClient({
  baseUrl: "http://127.0.0.1:42829",
  credentials: "include",
  timeoutMs: 15_000,
  workspace: {
    workspace_id: "ws_123",
    recovery_generation: "gen_1",
  },
  workspaceMode: "mutations",
  enforceWorkspace: true,
  onWorkspace(observed) {
    console.log("Bridge workspace:", observed.workspace_id);
  },
  hooks: {
    onRequest({ method, path, attempt }) {
      console.log(method, path, attempt);
    },
    onResponse({ path, response, durationMs }) {
      console.log(path, response.status, durationMs);
    },
    onError({ path, error }) {
      console.error(path, error);
    },
  },
});
```

Compose, draft, scheduled-send, send-outcome and recovery routes need a workspace.
The bridge returns 409 without one, so `workspace` is a required option on those
calls. A client created with `workspace` has the type `MxrClient<true>` and may
leave it out. `connectMxr()` returns such a client.

An app that stays open while the user changes mailbox can pass a tracker:

```ts
import { createMxrClient, createWorkspaceTracker } from "mxr-sdk";

const workspace = createWorkspaceTracker();
workspace.subscribe(() => console.log("Mailbox changed. Clear cached mail."));

const mxr = createMxrClient({ baseUrl: "http://127.0.0.1:42829", workspace });
```

The tracker learns the workspace from replies, and asks the daemon before the first
call that needs one. When the mailbox changes, calls in flight fail with
`WorkspaceConflictError`, so late replies never mix two mailboxes. Event streams
reconnect without their old replay position.

A 409 with the code `workspace_conflict` means that the daemon now serves another
mailbox. Connect again before you continue.

By default, the client sends `X-Mxr-Workspace` on mutations and on the reads that
need it. Set `workspaceMode: "all"` to send it on every request and event stream.
Every request also sends `X-Mxr-Protocol`. Compare the `PROTOCOL_VERSION` and
`MIN_PROTOCOL_VERSION` exports with `GET /api/v1/health` to detect a daemon that is
too old or too new.
`guard` runs before every request and event-stream connection. If it rejects, the
call fails with that error. When `enforceWorkspace: true`, the client throws
`WorkspaceConflictError` if the bridge responds with a different workspace owner.
