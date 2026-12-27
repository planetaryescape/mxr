import type { MxrClient, Schemas } from "./client.js";
import { expectReply } from "./client.js";
import { BridgeTimeoutError, MxrError, ProtocolMismatchError } from "./errors.js";
import {
  MIN_PROTOCOL_VERSION,
  PROTOCOL_VERSION,
  isProtocolCompatible,
} from "./protocol.js";
import { parseWorkspace, type WorkspaceOwner } from "./workspace.js";

/** Maximum bytes per attachment transfer chunk accepted by the daemon (256 KiB). */
export const MAX_ATTACHMENT_CHUNK_BYTES = 256 * 1024;
/** Maximum portable draft attachment size accepted by the daemon (25 MiB). */
export const MAX_DRAFT_ATTACHMENT_BYTES = 25 * 1024 * 1024;

const DEFAULT_ARCHIVE_POLL_MS = 50;
const DEFAULT_JOB_POLL_MS = 250;

/** Shared call options for high-level SDK workflows. */
export interface WorkflowCallOptions {
  signal?: AbortSignal | undefined;
  timeoutMs?: number | undefined;
  workspace?: WorkspaceOwner | undefined;
}

/** Input for {@link downloadAttachment}. */
export interface DownloadAttachmentInput {
  messageId: string;
  attachmentId: string;
}

/** Options for {@link downloadAttachment}. */
export interface DownloadAttachmentOptions extends WorkflowCallOptions {
  onProgress?: ((progress: { receivedBytes: number; totalBytes: number }) => void) | undefined;
}

/** Verified attachment payload returned by {@link downloadAttachment}. */
export interface DownloadedAttachmentData {
  messageId: string;
  attachmentId: string;
  filename: string;
  mimeType: string;
  lengthBytes: number;
  sha256: string;
  bytes: Uint8Array;
}

/** Input for {@link uploadAttachment} over a compose session. */
export interface UploadAttachmentInput {
  draftId: string;
  draftPath: string;
  accountId: string;
  filename: string;
  mimeType: string;
  bytes: Uint8Array;
  resourceId?: string | undefined;
  contentId?: string | null | undefined;
  contentLocation?: string | null | undefined;
  chunkSizeBytes?: number | undefined;
}

/** Options for {@link uploadAttachment}. */
export interface UploadAttachmentOptions extends WorkflowCallOptions {
  onProgress?: ((progress: { sentBytes: number; totalBytes: number }) => void) | undefined;
}

/** Finalized draft attachment metadata returned by {@link uploadAttachment}. */
export type UploadedAttachmentData = Schemas["ComposeAttachmentUploadResponse"] & {
  resourceId: string;
  sha256: string;
};

/** Input for {@link previewArchive}. */
export interface PreviewArchiveInput {
  messageIds: readonly string[];
  callerId?: string | undefined;
  operationId?: string | undefined;
  workspace?: WorkspaceOwner | undefined;
}

/** Options for polling workflows ({@link waitForArchive} and {@link waitForJob}). */
export interface WaitWorkflowOptions<T = unknown> extends WorkflowCallOptions {
  pollIntervalMs?: number | undefined;
  onPoll?: ((value: T) => void) | undefined;
}

export function decodeBase64Strict(encoded: string, expectedBytes: number): Uint8Array {
  if (
    typeof encoded !== "string" ||
    encoded.length !== Math.ceil(expectedBytes / 3) * 4 ||
    !/^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/.test(encoded)
  ) {
    throw new MxrError("Attachment chunk contained invalid base64 data.", "invalid_attachment_chunk");
  }
  let binary: string;
  try {
    binary = atob(encoded);
  } catch (error) {
    throw new MxrError("Attachment chunk contained invalid base64 data.", "invalid_attachment_chunk", {
      cause: error,
    });
  }
  if (binary.length !== expectedBytes) {
    throw new MxrError("Attachment chunk decoded to an unexpected byte length.", "invalid_attachment_chunk");
  }
  const bytes = new Uint8Array(expectedBytes);
  for (let i = 0; i < expectedBytes; i += 1) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

export function encodeBase64Bytes(bytes: Uint8Array): string {
  const chunkSize = 0x8000;
  let binary = "";
  for (let offset = 0; offset < bytes.length; offset += chunkSize) {
    const slice = bytes.subarray(offset, Math.min(offset + chunkSize, bytes.length));
    binary += String.fromCharCode(...slice);
  }
  return btoa(binary);
}

export async function sha256Hex(bytes: Uint8Array): Promise<string> {
  const copy = new Uint8Array(bytes.byteLength);
  copy.set(bytes);
  const digest = new Uint8Array(await globalThis.crypto.subtle.digest("SHA-256", copy.buffer));
  return Array.from(digest, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

function sleepAbortable(ms: number, signal?: AbortSignal): Promise<void> {
  if (ms <= 0) {
    signal?.throwIfAborted();
    return Promise.resolve();
  }
  signal?.throwIfAborted();
  return new Promise<void>((resolve, reject) => {
    const onAbort = () => {
      clearTimeout(timer);
      reject(signal?.reason ?? new DOMException("The operation was aborted.", "AbortError"));
    };
    const timer = setTimeout(() => {
      signal?.removeEventListener("abort", onAbort);
      resolve();
    }, ms);
    signal?.addEventListener("abort", onAbort, { once: true });
  });
}

function remainingTimeoutMs(deadline: number | undefined, totalTimeoutMs: number | undefined): number | undefined {
  if (deadline === undefined) return undefined;
  const remaining = deadline - Date.now();
  if (remaining <= 0) {
    throw new BridgeTimeoutError(totalTimeoutMs ?? 0);
  }
  return remaining;
}

/**
 * Queries `GET /api/v1/health` and verifies that the bridge protocol range is compatible with this SDK.
 * Throws {@link ProtocolMismatchError} when incompatible.
 */
export async function checkBridgeProtocol(
  client: MxrClient<boolean>,
  options: Pick<WorkflowCallOptions, "signal" | "timeoutMs"> = {},
): Promise<Schemas["HealthResponse"]> {
  const health = await client.get("/api/v1/health", {
    signal: options.signal,
    timeoutMs: options.timeoutMs,
  });
  const remoteVersion = health?.protocol_version;
  const remoteMin = health?.min_protocol_version ?? remoteVersion;
  if (
    typeof remoteVersion !== "number" ||
    !Number.isInteger(remoteVersion) ||
    typeof remoteMin !== "number" ||
    !Number.isInteger(remoteMin)
  ) {
    throw new ProtocolMismatchError(
      -1,
      -1,
      PROTOCOL_VERSION,
      MIN_PROTOCOL_VERSION,
      "Bridge health response did not include valid protocol version numbers.",
    );
  }
  if (!isProtocolCompatible(remoteVersion, remoteMin)) {
    throw new ProtocolMismatchError(
      remoteVersion,
      remoteMin,
      PROTOCOL_VERSION,
      MIN_PROTOCOL_VERSION,
    );
  }
  return health;
}

/**
 * Downloads an attachment in bounded chunks and verifies its byte length and SHA-256 digest.
 */
export async function downloadAttachment(
  client: MxrClient<boolean>,
  input: DownloadAttachmentInput,
  options: DownloadAttachmentOptions = {},
): Promise<DownloadedAttachmentData> {
  options.signal?.throwIfAborted();
  const metadata = await client.post("/api/v1/mail/attachments/transfer/metadata", {
    body: {
      message_id: input.messageId,
      attachment_id: input.attachmentId,
    },
    signal: options.signal,
    timeoutMs: options.timeoutMs,
    workspace: options.workspace,
  });

  if (
    !metadata ||
    metadata.message_id !== input.messageId ||
    metadata.attachment_id !== input.attachmentId ||
    typeof metadata.filename !== "string" ||
    typeof metadata.mime_type !== "string" ||
    !Number.isSafeInteger(metadata.length_bytes) ||
    metadata.length_bytes < 0 ||
    !Number.isSafeInteger(metadata.max_chunk_bytes) ||
    metadata.max_chunk_bytes < 1 ||
    metadata.max_chunk_bytes > MAX_ATTACHMENT_CHUNK_BYTES ||
    typeof metadata.sha256 !== "string" ||
    !/^[0-9a-f]{64}$/.test(metadata.sha256)
  ) {
    throw new MxrError("Bridge returned invalid attachment transfer metadata.", "invalid_attachment_metadata");
  }

  const bytes = new Uint8Array(metadata.length_bytes);
  let offset = 0;
  while (offset < metadata.length_bytes) {
    options.signal?.throwIfAborted();
    const length = Math.min(metadata.max_chunk_bytes, metadata.length_bytes - offset);
    const chunk = await client.get("/api/v1/mail/attachments/transfer/chunk", {
      params: {
        query: {
          message_id: input.messageId,
          attachment_id: input.attachmentId,
          offset,
          length,
        },
      },
      signal: options.signal,
      timeoutMs: options.timeoutMs,
      workspace: options.workspace,
    });
    if (
      !chunk ||
      chunk.message_id !== input.messageId ||
      chunk.attachment_id !== input.attachmentId ||
      chunk.offset !== offset
    ) {
      throw new MxrError("Bridge returned a mismatched attachment chunk.", "invalid_attachment_chunk");
    }
    const decoded = decodeBase64Strict(chunk.data_base64, length);
    bytes.set(decoded, offset);
    offset += length;
    options.onProgress?.({ receivedBytes: offset, totalBytes: metadata.length_bytes });
  }

  const digest = await sha256Hex(bytes);
  if (digest !== metadata.sha256) {
    throw new MxrError(
      "Downloaded attachment failed SHA-256 integrity verification.",
      "attachment_integrity_error",
    );
  }

  return {
    messageId: metadata.message_id,
    attachmentId: metadata.attachment_id,
    filename: metadata.filename,
    mimeType: metadata.mime_type,
    lengthBytes: metadata.length_bytes,
    sha256: digest,
    bytes,
  };
}

/**
 * Uploads attachment bytes to an active compose session in bounded base64 chunks and finalizes the draft revision.
 */
export async function uploadAttachment(
  client: MxrClient<boolean>,
  input: UploadAttachmentInput,
  options: UploadAttachmentOptions = {},
): Promise<UploadedAttachmentData> {
  options.signal?.throwIfAborted();
  if (input.bytes.byteLength > MAX_DRAFT_ATTACHMENT_BYTES) {
    throw new MxrError(
      `Attachment exceeds the ${MAX_DRAFT_ATTACHMENT_BYTES} byte managed-resource limit.`,
      "attachment_too_large",
    );
  }
  const chunkSize = input.chunkSizeBytes ?? MAX_ATTACHMENT_CHUNK_BYTES;
  if (!Number.isSafeInteger(chunkSize) || chunkSize < 1 || chunkSize > MAX_ATTACHMENT_CHUNK_BYTES) {
    throw new MxrError(
      `chunkSizeBytes must be between 1 and ${MAX_ATTACHMENT_CHUNK_BYTES}.`,
      "invalid_chunk_size",
    );
  }

  const resourceId = input.resourceId ?? globalThis.crypto.randomUUID();
  const sha256 = await sha256Hex(input.bytes);
  const metadata: Schemas["DraftAttachment"] = {
    id: resourceId,
    draft_id: input.draftId,
    account_id: input.accountId,
    filename: input.filename,
    mime_type: input.mimeType,
    content_id: input.contentId ?? null,
    content_location: input.contentLocation ?? null,
    length_bytes: input.bytes.byteLength,
    sha256,
  };

  const callAttachment = (body: Schemas["ComposeSessionAttachmentRequest"]) =>
    client.request<Schemas["ComposeAttachmentResponse"]>("post", "/api/v1/mail/compose/session/attachment", {
      body,
      signal: options.signal,
      timeoutMs: options.timeoutMs,
      workspace: options.workspace,
    });

  const beginReply = await callAttachment({
    account_id: input.accountId,
    draft_path: input.draftPath,
    operation: "begin",
    metadata,
  });
  if (
    !beginReply ||
    typeof beginReply !== "object" ||
    !("revision" in beginReply) ||
    typeof beginReply.revision !== "number"
  ) {
    throw new MxrError("Bridge returned an unexpected upload begin response.", "unexpected_reply");
  }
  const expectedRevision = beginReply.revision;

  let offset = 0;
  while (offset < input.bytes.byteLength) {
    options.signal?.throwIfAborted();
    const end = Math.min(offset + chunkSize, input.bytes.byteLength);
    const slice = input.bytes.subarray(offset, end);
    const chunkReply = await callAttachment({
      account_id: input.accountId,
      draft_path: input.draftPath,
      operation: "chunk",
      resource_id: resourceId,
      offset,
      content_base64: encodeBase64Bytes(slice),
    });
    if (!chunkReply || typeof chunkReply !== "object" || !("ok" in chunkReply) || !chunkReply.ok) {
      throw new MxrError("Bridge returned an unexpected upload chunk response.", "unexpected_reply");
    }
    offset = end;
    options.onProgress?.({ sentBytes: offset, totalBytes: input.bytes.byteLength });
  }

  const finalizeReply = await callAttachment({
    account_id: input.accountId,
    draft_path: input.draftPath,
    operation: "finalize",
    resource_id: resourceId,
    expected_revision: expectedRevision,
  });
  if (
    !finalizeReply ||
    typeof finalizeReply !== "object" ||
    !("path" in finalizeReply) ||
    typeof finalizeReply.path !== "string"
  ) {
    throw new MxrError("Bridge returned an unexpected upload finalize response.", "unexpected_reply");
  }

  return {
    ...finalizeReply,
    resourceId,
    sha256,
  };
}

/**
 * Plans a recoverable archive operation without executing it. Pass the returned operation to {@link submitArchive}.
 */
export async function previewArchive(
  client: MxrClient<boolean>,
  input: PreviewArchiveInput,
  options: WorkflowCallOptions = {},
): Promise<Schemas["ArchiveOperationData"]> {
  options.signal?.throwIfAborted();
  let workspace = input.workspace ?? options.workspace;
  if (!workspace) {
    const wsReply = await client.get("/api/v1/mail/archive-operations/workspace", {
      signal: options.signal,
      timeoutMs: options.timeoutMs,
    });
    workspace = parseWorkspace(wsReply?.workspace);
    if (!workspace) {
      throw new MxrError("Bridge did not return a valid archive workspace.", "invalid_workspace");
    }
  }

  const identity: Schemas["ArchiveIdentityData"] = {
    workspace,
    caller_id: input.callerId ?? globalThis.crypto.randomUUID(),
    operation_id: input.operationId ?? globalThis.crypto.randomUUID(),
  };

  const reply = await client.post("/api/v1/mail/archive-operations/preview", {
    body: {
      identity,
      mutation: {
        mutation: "Archive",
        message_ids: [...input.messageIds],
      },
    },
    signal: options.signal,
    timeoutMs: options.timeoutMs,
    workspace,
  });
  return expectReply(reply, "ArchiveOperation").operation;
}

/**
 * Submits a previewed archive operation. Repeating submission with the same identity is idempotent.
 */
export async function submitArchive(
  client: MxrClient<boolean>,
  operation: Schemas["ArchiveOperationData"],
  options: WorkflowCallOptions = {},
): Promise<Schemas["ArchiveOperationData"]> {
  options.signal?.throwIfAborted();
  const workspace = options.workspace ?? operation.identity.workspace;
  const reply = await client.post("/api/v1/mail/archive-operations/submit", {
    body: {
      identity: operation.identity,
      review_id: operation.review_id,
      mutation: {
        mutation: "Archive",
        message_ids: operation.items.map((item) => item.message_id),
      },
    },
    signal: options.signal,
    timeoutMs: options.timeoutMs,
    workspace,
  });
  return expectReply(reply, "ArchiveOperation").operation;
}

/**
 * Polls a submitted archive operation until it is no longer running.
 */
export async function waitForArchive(
  client: MxrClient<boolean>,
  identity: Schemas["ArchiveIdentityData"],
  options: WaitWorkflowOptions<Schemas["ArchiveOperationData"]> = {},
): Promise<Schemas["ArchiveOperationData"]> {
  const pollIntervalMs = options.pollIntervalMs ?? DEFAULT_ARCHIVE_POLL_MS;
  const deadline = options.timeoutMs !== undefined && options.timeoutMs > 0
    ? Date.now() + options.timeoutMs
    : undefined;
  const workspace = options.workspace ?? identity.workspace;

  for (;;) {
    options.signal?.throwIfAborted();
    const attemptTimeout = remainingTimeoutMs(deadline, options.timeoutMs);
    const reply = await client.post("/api/v1/mail/archive-operations/query", {
      body: { identity },
      signal: options.signal,
      timeoutMs: attemptTimeout,
      workspace,
    });
    const operation = expectReply(reply, "ArchiveOperation").operation;
    options.onPoll?.(operation);
    if (!operation.running) {
      return operation;
    }
    const afterPollRemaining = remainingTimeoutMs(deadline, options.timeoutMs);
    const waitMs = afterPollRemaining !== undefined
      ? Math.min(pollIntervalMs, afterPollRemaining)
      : pollIntervalMs;
    await sleepAbortable(waitMs, options.signal);
  }
}

/**
 * Polls a background daemon job until its status is no longer `"queued"` or `"running"`.
 * A failed job resolves with its `JobData` so callers can inspect `status` and `error`.
 */
export async function waitForJob(
  client: MxrClient<boolean>,
  jobId: string,
  options: WaitWorkflowOptions<Schemas["JobData"]> = {},
): Promise<Schemas["JobData"]> {
  const pollIntervalMs = options.pollIntervalMs ?? DEFAULT_JOB_POLL_MS;
  const deadline = options.timeoutMs !== undefined && options.timeoutMs > 0
    ? Date.now() + options.timeoutMs
    : undefined;

  for (;;) {
    options.signal?.throwIfAborted();
    const attemptTimeout = remainingTimeoutMs(deadline, options.timeoutMs);
    const reply = await client.get("/api/v1/mail/jobs/{job_id}", {
      params: { path: { job_id: jobId } },
      signal: options.signal,
      timeoutMs: attemptTimeout,
      workspace: options.workspace,
    });
    const job = expectReply(reply, "Job").job;
    options.onPoll?.(job);
    if (job.status !== "queued" && job.status !== "running") {
      return job;
    }
    const afterPollRemaining = remainingTimeoutMs(deadline, options.timeoutMs);
    const waitMs = afterPollRemaining !== undefined
      ? Math.min(pollIntervalMs, afterPollRemaining)
      : pollIntervalMs;
    await sleepAbortable(waitMs, options.signal);
  }
}

/** Query parameters for listing unified calendar events across all sources. */
export interface ListCalendarEventsInput {
  account?: string;
  limit?: number;
  sinceUtc?: number;
}

/** Lists detected calendar events (invites, schema.org bookings, and classified event mail). */
export async function listCalendarEvents(
  client: MxrClient<boolean>,
  input: ListCalendarEventsInput = {},
  options: WorkflowCallOptions = {},
): Promise<Schemas["CalendarEventData"][]> {
  const response = await client.get("/api/v1/mail/events", {
    params: {
      query: {
        limit: input.limit ?? 200,
        account: input.account || undefined,
        since_utc: input.sinceUtc,
      },
    },
    signal: options.signal,
    timeoutMs: options.timeoutMs,
    workspace: options.workspace,
  });
  return response.events;
}

/** Exports an RFC 5545 iCalendar payload and filename for a message calendar event. */
export async function exportCalendarIcs(
  client: MxrClient<boolean>,
  messageId: string,
  options: WorkflowCallOptions = {},
): Promise<Schemas["CalendarIcsResponse"]> {
  return client.get("/api/v1/mail/events/{message_id}/ics", {
    params: {
      path: {
        message_id: messageId,
      },
    },
    signal: options.signal,
    timeoutMs: options.timeoutMs,
    workspace: options.workspace,
  });
}

/** Options for pushing or deleting a calendar event on a configured CalDAV calendar. */
export interface CalDavWriteOptions extends WorkflowCallOptions {
  dryRun?: boolean;
  force?: boolean;
}

export interface ListCalDavEventsInput {
  startUtc?: number;
  endUtc?: number;
  limit?: number;
}

export interface CalDavEventsData {
  events: Schemas["CalDavEventData"][];
  connected: boolean;
  host?: string | null;
}

/** Checks whether opt-in CalDAV calendar write-back is connected. */
export async function getCalDavStatus(
  client: MxrClient<boolean>,
  options: WorkflowCallOptions = {},
): Promise<Schemas["CalDavStatusData"]> {
  const response = await client.get("/api/v1/mail/caldav", {
    signal: options.signal,
    timeoutMs: options.timeoutMs,
    workspace: options.workspace,
  });
  return response.status;
}

/** Lists events from the connected CalDAV calendar within an optional UTC epoch-second window. */
export async function listCalDavEvents(
  client: MxrClient<boolean>,
  input: ListCalDavEventsInput = {},
  options: WorkflowCallOptions = {},
): Promise<CalDavEventsData> {
  return client.get("/api/v1/mail/caldav/events", {
    params: {
      query: {
        start_utc: input.startUtc,
        end_utc: input.endUtc,
        limit: input.limit,
      },
    },
    signal: options.signal,
    timeoutMs: options.timeoutMs,
    workspace: options.workspace,
  });
}

/** Connects an opt-in CalDAV calendar collection (verified first) or disconnects with null. */
export async function setCalDavConnection(
  client: MxrClient<boolean>,
  connection: Schemas["CalDavConnectionData"] | null,
  options: WorkflowCallOptions = {},
): Promise<Schemas["CalDavStatusData"]> {
  const response = await client.post("/api/v1/mail/caldav", {
    body: { connection },
    signal: options.signal,
    timeoutMs: options.timeoutMs,
    workspace: options.workspace,
  });
  return response.status;
}

/** Previews or pushes a detected calendar event to the configured CalDAV calendar. */
export async function pushCalendarEventToCalDav(
  client: MxrClient<boolean>,
  messageId: string,
  options: CalDavWriteOptions = {},
): Promise<Schemas["CalDavWriteData"]> {
  const response = await client.post("/api/v1/mail/events/{message_id}/caldav/push", {
    params: {
      path: {
        message_id: messageId,
      },
    },
    body: {
      dry_run: options.dryRun ?? false,
      force: options.force ?? false,
    },
    signal: options.signal,
    timeoutMs: options.timeoutMs,
    workspace: options.workspace,
  });
  return response.result;
}

/** Previews or removes a previously pushed calendar event from the configured CalDAV calendar. */
export async function deleteCalendarEventFromCalDav(
  client: MxrClient<boolean>,
  messageId: string,
  options: CalDavWriteOptions = {},
): Promise<Schemas["CalDavWriteData"]> {
  const response = await client.post("/api/v1/mail/events/{message_id}/caldav/delete", {
    params: {
      path: {
        message_id: messageId,
      },
    },
    body: {
      dry_run: options.dryRun ?? false,
      force: options.force ?? false,
    },
    signal: options.signal,
    timeoutMs: options.timeoutMs,
    workspace: options.workspace,
  });
  return response.result;
}
