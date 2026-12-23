import {
  createMxrClient,
  createWorkspaceTracker,
  expectReply,
  isAbortError,
  isBridgeNetworkError,
  isBridgeRequestError,
  isBridgeTimeoutError,
  isBridgeUnauthorizedError,
  isMxrError,
  isMxrIpcError,
  isProtocolMismatchError,
  isWorkspaceConflictError,
  isProtocolCompatible,
  downloadAttachment,
  uploadAttachment,
  previewArchive,
  submitArchive,
  waitForArchive,
  waitForJob,
  type DaemonEvent,
  type MxrClient,
  type Schemas,
} from "../dist/index.js";
import { createFakeMxrBridge } from "../dist/testing.js";

type Assert<T extends true> = T;
type Equal<A, B> = (<T>() => T extends A ? 1 : 2) extends <T>() => T extends B ? 1 : 2
  ? true
  : false;

const client = createMxrClient({ baseUrl: "http://127.0.0.1:42829" });

const _health = client.get("/api/v1/health");
const _status = client.get("/api/v1/admin/status");
const _search = client.get("/api/v1/mail/search", {
  params: { query: { q: "from:alice@example.com", limit: 10 } },
});

// @ts-expect-error unknown path must fail compilation
client.get("/api/v1/status");

// @ts-expect-error required path parameter id must be supplied
client.get("/api/v1/mail/assistant/conversations/{id}");

const _conv = client.get("/api/v1/mail/assistant/conversations/{id}", {
  params: { path: { id: "conv_1" } },
});

client.get("/api/v1/mail/assistant/conversations/{id}/steps/{call_id}/rows", {
  // @ts-expect-error required query parameter seq must be supplied
  params: { path: { id: "conv_1", call_id: "call_1" } },
});

const _steps = client.get("/api/v1/mail/assistant/conversations/{id}/steps/{call_id}/rows", {
  params: { path: { id: "conv_1", call_id: "call_1" }, query: { seq: 1 } },
});

// @ts-expect-error required request body must be supplied
client.post("/api/v1/mail/archive-operations/query");

const _blob = client.get("/api/v1/health", { parseAs: "blob" });
const _bytes = client.get("/api/v1/health", { parseAs: "bytes" });
const _buffer = client.get("/api/v1/health", { parseAs: "arrayBuffer" });
const _text = client.get("/api/v1/health", { parseAs: "text" });
const _resp = client.get("/api/v1/health", { parseAs: "response" });

type _CheckBlob = Assert<Equal<Awaited<typeof _blob>, Blob>>;
type _CheckBytes = Assert<Equal<Awaited<typeof _bytes>, Uint8Array>>;
type _CheckBuffer = Assert<Equal<Awaited<typeof _buffer>, ArrayBuffer>>;
type _CheckText = Assert<Equal<Awaited<typeof _text>, string>>;
type _CheckResp = Assert<Equal<Awaited<typeof _resp>, Response>>;

const _keyPrefix = client.queryKey("/api/v1/mail/search");
type _CheckPrefixLen = Assert<Equal<(typeof _keyPrefix)["length"], 2>>;
type _CheckPrefixPath = Assert<Equal<(typeof _keyPrefix)[1], "/api/v1/mail/search">>;

const _key = client.queryKey("/api/v1/mail/search", { query: { q: "invoice" } });
type _CheckKeyLen = Assert<Equal<(typeof _key)["length"], 3>>;
type _CheckKeyHead = Assert<Equal<(typeof _key)[0], "mxr">>;
type _CheckKeyPath = Assert<Equal<(typeof _key)[1], "/api/v1/mail/search">>;

const _inlineBytes = client.get("/api/v1/mail/messages/{message_id}/inline-image", {
  params: { path: { message_id: "m1" }, query: { source: "cid:logo@example.com" } },
  parseAs: "bytes",
});
type _CheckInlineBytes = Assert<Equal<Awaited<typeof _inlineBytes>, Uint8Array>>;

client.get("/api/v1/mail/messages/{message_id}/inline-image", {
  params: { path: { message_id: "m1" }, query: { source: "cid:logo@example.com" } },
  // @ts-expect-error binary endpoint must reject parseAs json
  parseAs: "json",
});

// @ts-expect-error binary endpoint requires explicit binary parseAs
client.get("/api/v1/mail/messages/{message_id}/inline-image", {
  params: { path: { message_id: "m1" }, query: { source: "cid:logo@example.com" } },
});

async function checkDirectConcreteReply(): Promise<Schemas["MessageBody"]> {
  const reply = await client.get("/api/v1/mail/messages/{message_id}/body", {
    params: { path: { message_id: "m1" } },
  });
  return reply.body;
}

async function checkExpectReply(): Promise<string | null | undefined> {
  const reply = await client.post("/api/v1/mail/mutations/undo", {
    body: { mutation_id: "mut_1" },
  });
  const result = expectReply(reply, "MutationResult");
  return result.result.mutation_id;
}

function checkEventNarrowing(event: DaemonEvent): string {
  switch (event.type) {
    case "SyncCompleted": {
      const account: string = event.account_id;
      const synced: number = event.messages_synced;
      return `${account}:${synced}`;
    }
    case "SyncError": {
      const err: string = event.error;
      return err;
    }
    case "NewMessages": {
      const envelopes: Schemas["Envelope"][] = event.envelopes;
      return String(envelopes.length);
    }
    case "Unknown": {
      return event.event ?? "unknown";
    }
    default:
      return event.type;
  }
}

// @ts-expect-error bodyless GET route must reject body option
client.get("/api/v1/admin/status", { body: { bogus: true } });

// @ts-expect-error parameterless GET route must reject params option
client.get("/api/v1/admin/status", { params: { query: { bogus: true } } });

// @ts-expect-error parameterless route must reject second arg in queryKey
client.queryKey("/api/v1/admin/status", { query: { bogus: true } });

function checkAbortGuard(err: unknown): string | undefined {
  if (isAbortError(err)) {
    return err.name;
  }
  return undefined;
}

function checkErrorGuard(err: unknown): number | undefined {
  if (isBridgeRequestError(err)) {
    return err.status;
  }
  return undefined;
}

const owner = { workspace_id: "ws", recovery_generation: "gen" };
const bound = createMxrClient({ workspace: owner });
const boundLater = createMxrClient({ workspace: () => owner });
const maybeBound = createMxrClient({ workspace: (): typeof owner | undefined => undefined });

// @ts-expect-error an unbound client must name the workspace on routes that need one
client.get("/api/v1/mail/drafts");
// @ts-expect-error a workspace that can be undefined does not bind the client
maybeBound.get("/api/v1/mail/drafts");
client.del("/api/v1/mail/scheduled-sends/{draft_id}", {
  params: { path: { draft_id: "d1" } },
  workspace: owner,
});
// @ts-expect-error cancelling a send needs a workspace
client.del("/api/v1/mail/scheduled-sends/{draft_id}", { params: { path: { draft_id: "d1" } } });
bound.get("/api/v1/mail/drafts");
boundLater.del("/api/v1/mail/scheduled-sends/{draft_id}", {
  params: { path: { draft_id: "d1" } },
});

const followed = createMxrClient({ workspace: createWorkspaceTracker() });
followed.get("/api/v1/mail/drafts");
followed.post("/api/v1/mail/mutations/undo", {
  body: { mutation_id: "m1" },
  sendBefore: Date.now() + 1_000,
});
followed
  .subscribeEvents({
    onEvent() {},
    onStatus: ({ state }) => state satisfies "connecting" | "connected" | "reconnecting" | "closed",
    onCursor: (cursor) => cursor satisfies string | undefined,
  })
  .reconnect({ resume: false });

const acceptsAny: MxrClient = bound;
// @ts-expect-error an unbound client is not a bound one
const needsBound: MxrClient<true> = client;

async function checkRemoteReady(): Promise<Schemas["RemoteCapability"][]> {
  return (await client.get("/api/v1/remote/ready")).capabilities;
}

async function checkWorkflowTypes(): Promise<void> {
  const fake = createFakeMxrBridge();
  const compatible: boolean = isProtocolCompatible(39, 36);
  const downloaded = await downloadAttachment(fake.client, {
    messageId: "m1",
    attachmentId: "a1",
  });
  const _bytes: Uint8Array = downloaded.bytes;
  const uploaded = await uploadAttachment(fake.client, {
    draftId: "d1",
    draftPath: "/tmp/d.md",
    accountId: "a1",
    filename: "a.txt",
    mimeType: "text/plain",
    bytes: _bytes,
  });
  const _rev: number = uploaded.revision;
  const op = await previewArchive(fake.client, { messageIds: ["m1"] });
  const submitted = await submitArchive(fake.client, op);
  const settled = await waitForArchive(fake.client, submitted.identity);
  const job = await waitForJob(fake.client, "j1");
  void [compatible, _rev, settled.accepted, job.status, isMxrIpcError, isProtocolMismatchError];
}

void [
  acceptsAny,
  needsBound,
  checkRemoteReady,
  checkWorkflowTypes,
  _health,
  _status,
  _search,
  _conv,
  _steps,
  _blob,
  _bytes,
  _buffer,
  _text,
  _resp,
  _keyPrefix,
  _key,
  _inlineBytes,
  checkDirectConcreteReply,
  checkExpectReply,
  checkEventNarrowing,
  checkAbortGuard,
  checkErrorGuard,
];

export function guardsStayDistinctAfterIsMxrError(error: unknown): string | number | undefined {
  if (!isMxrError(error)) return undefined;
  if (isBridgeUnauthorizedError(error)) return error.status;
  if (isBridgeNetworkError(error)) return error.code;
  if (isBridgeTimeoutError(error)) return error.timeoutMs;
  if (isWorkspaceConflictError(error)) return error.expected?.workspace_id;
  if (isBridgeRequestError(error)) return error.status;
  return error.code;
}
