# @planetaryescape/mxr-client

Typed TypeScript client for the mxr local HTTP bridge (`mxr-web`). Zero runtime
dependencies. Requires Node `>=20` for `/node` helpers or any modern Fetch
runtime (browsers, Bun, Deno, Node) for the root export.

## Methods

The client exposes typed `get`, `post`, `put`, `patch`, and `del` (for HTTP
`DELETE`) methods, plus `request`, `requestRaw`, `queryKey`, `events`, and
`subscribeEvents`.

## Entrypoints

- `@planetaryescape/mxr-client`: runtime-agnostic client, OpenAPI types
  (`paths`, `components`, `Schemas`, `Reply`, `expectReply`), typed errors,
  workspace helpers, and SSE event streaming (`events()` and `subscribeEvents()`).
  Safe for browsers, Bun, Deno, and Node.
- `@planetaryescape/mxr-client/node`: Node helpers that discover local
  `bridge-port` and `bridge-token` files on disk (`createLocalMxrClient`,
  `discoverLocalBridge`, `resolveLocalBridgeUrlSync`).
- Focused subpaths for low-level utilities: `@planetaryescape/mxr-client/errors`,
  `@planetaryescape/mxr-client/events`, `@planetaryescape/mxr-client/sse`,
  `@planetaryescape/mxr-client/workspace`, and
  `@planetaryescape/mxr-client/generated`.

## Quick start (Node)

`createLocalMxrClient()` finds the active local bridge port and bearer token on
disk. If the daemon rotates its token after a restart, the client refreshes the
token on `401` and retries the request once.

```ts
import { createLocalMxrClient } from "@planetaryescape/mxr-client/node";

const mxr = await createLocalMxrClient();
const status = await mxr.get("/api/v1/admin/status");
const page = await mxr.get("/api/v1/mail/search", {
  params: { query: { q: 'subject:"Run failed"', limit: 10 } },
});

for (const group of page.groups) {
  for (const row of group.rows) {
    console.log(row.subject, row.snippet);
  }
}
console.log("Total messages:", status.total_messages);
```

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
import { expectReply } from "@planetaryescape/mxr-client";

const undo = await mxr.post("/api/v1/mail/mutations/undo", {
  body: { mutation_id: "mut_1" },
});
const { result } = expectReply(undo, "MutationResult");
console.log(result.mutation_id);
```

## Binary and raw responses (`parseAs` and `requestRaw`)

Non-JSON routes require an explicit `parseAs` mode (`"bytes"`, `"blob"`,
`"arrayBuffer"`, `"text"`, or `"response"`). This prevents JSON parsing errors
on binary payloads. Use `requestRaw()` when you need raw status codes such as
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
- `isWorkspaceConflictError(error)`: workspace mismatch when `enforceWorkspace`
  is enabled.
- `isBridgeRequestError(error)`: other non-2xx HTTP responses (`status`, `code`,
  `details`, `retryAfterMs`, `requestId`, `workspace`).
- `isBridgeTimeoutError(error)`: `timeoutMs` or `expiresAt` expired.
- `isBridgeNetworkError(error)`: connection or transport failure.
- `isAbortError(error)`: caller aborted via `AbortSignal`.

```ts
import {
  isAbortError,
  isBridgeRequestError,
  isBridgeTimeoutError,
  isBridgeUnauthorizedError,
  isWorkspaceConflictError,
} from "@planetaryescape/mxr-client";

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
- Pass `timeoutMs` for a per-attempt timeout, `expiresAt` (epoch ms) for an
  absolute deadline across retries, and `signal` for caller cancellation.

## Browser setup, hooks, and workspace pinning

```ts
import { createMxrClient } from "@planetaryescape/mxr-client";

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

Set `workspaceMode: "all"` to send `X-Mxr-Workspace` on reads as well as
mutations. When `enforceWorkspace: true`, the client throws
`WorkspaceConflictError` if the bridge responds with a different workspace owner.
