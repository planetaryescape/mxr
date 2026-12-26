import { createHash, randomBytes, randomUUID } from "node:crypto";
import { constants as fsConstants } from "node:fs";
import { open } from "node:fs/promises";
import { createConnection, isIP, type Socket } from "node:net";
import { homedir } from "node:os";
import { isAbsolute, join } from "node:path";
import { connect as tlsConnect, type TLSSocket } from "node:tls";

import { expectReply, type ResponseData, type Schemas } from "./client.js";
import { defaultBridgeConfigDirs, type LocalBridgeDiscoveryOptions } from "./discovery.js";
import {
  BridgeNetworkError,
  BridgeTimeoutError,
  MxrConnectionError,
  MxrError,
  MxrIpcError,
  ProtocolMismatchError,
  WorkspaceConflictError,
  isAbortError,
  isMxrConnectionError,
  parseJsonObject,
} from "./errors.js";
import { normalizeDaemonEvent, type DaemonEvent, type DaemonEventHandler } from "./events.js";
import { MIN_PROTOCOL_VERSION, PROTOCOL_VERSION, isProtocolCompatible } from "./protocol.js";
import type { EventStreamStatus, EventSubscription } from "./sse.js";
import { parseWorkspace, sameWorkspaceOwner, type WorkspaceOwner } from "./workspace.js";
import {
  MAX_ATTACHMENT_CHUNK_BYTES,
  MAX_DRAFT_ATTACHMENT_BYTES,
  decodeBase64Strict,
  encodeBase64Bytes,
  sha256Hex,
  type DownloadAttachmentInput,
  type DownloadAttachmentOptions,
  type DownloadedAttachmentData,
  type PreviewArchiveInput,
  type WaitWorkflowOptions,
  type WorkflowCallOptions,
} from "./workflows.js";

/** Maximum serialized JSON IPC frame size in bytes (16 MiB). */
export const IPC_MAX_FRAME_BYTES = 16 * 1024 * 1024;

const DEFAULT_IPC_TIMEOUT_MS = 30_000;
const HANDSHAKE_TIMEOUT_MS = 10_000;
const OWN_HOST_PROBE_TIMEOUT_MS = 1_000;
const DEFAULT_ARCHIVE_POLL_MS = 50;
const DEFAULT_JOB_POLL_MS = 250;
const STATE_FILE = "client-connection.json";
const DECLARATION_PIPELINING_HEADER = "x-mxr-declaration-pipelining";
const WS_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/** Parsed direct daemon IPC endpoint address. */
export type ParsedIpcAddress =
  | { readonly kind: "unix"; readonly path: string }
  | { readonly kind: "tcp"; readonly host: string; readonly port: number }
  | { readonly kind: "wss"; readonly url: string; readonly origin: string };

/** Client surface tag declared during the IPC handshake. */
export type IpcClientKind =
  | "human"
  | "tui"
  | "cli"
  | "script"
  | "web"
  | "daemon"
  | "agent"
  | "mcp"
  | "assistant";

/** Tagged IPC request object matching `sdks/ipc-schema.json` (`{ cmd: "...", ... }`). */
export interface IpcRequest {
  readonly cmd: string;
  readonly [key: string]: unknown;
}

/** Optional TLS settings for paired `wss://` IPC connections. */
export interface IpcTlsOptions {
  ca?: string | Uint8Array | readonly (string | Uint8Array)[] | undefined;
  rejectUnauthorized?: boolean | undefined;
  servername?: string | undefined;
}

/** Credentials for a paired remote `wss://` IPC connection. */
export interface IpcRemoteAuth {
  clientId: string;
  mailSecret: string;
}

/** Options for {@link connectMxrIpc}. */
export interface ConnectMxrIpcOptions extends LocalBridgeDiscoveryOptions {
  /** Direct daemon address (`unix://...`, `tcp://127.0.0.1:...`, `wss://...`, or raw socket path). */
  address?: string | undefined;
  /** Explicit local Unix socket path. Overrides profile socket discovery. */
  socketPath?: string | undefined;
  /** Bearer token for loopback `tcp://` IPC endpoints. */
  token?: string | undefined;
  /** Paired remote credentials when connecting directly to a `wss://` endpoint. */
  remoteAuth?: IpcRemoteAuth | undefined;
  /** TLS configuration for `wss://` connections (for example custom root CA in tests). */
  tls?: IpcTlsOptions | undefined;
  /** Cooperative client kind declared to the daemon (defaults to `"script"`). */
  clientKind?: IpcClientKind | undefined;
  /** Restrict this IPC connection to strict local reads (`RestrictToLocalReads`). */
  localReadsOnly?: boolean | undefined;
  /** Pin this client to an expected workspace owner. */
  workspace?: WorkspaceOwner | undefined;
  /** Default per-request timeout in milliseconds (defaults to `30000`). */
  timeoutMs?: number | undefined;
  /** Maximum reconnect retries for safe read commands on transient disconnect (defaults to `1`). */
  maxReadRetries?: number | undefined;
  /** Cancels the initial connection handshake. */
  signal?: AbortSignal | undefined;
}

/** Per-request options for {@link MxrIpcClient.call}. */
export interface IpcCallOptions {
  timeoutMs?: number | undefined;
  signal?: AbortSignal | undefined;
  workspace?: WorkspaceOwner | undefined;
  retry?: boolean | undefined;
}

/** Options for {@link MxrIpcClient.subscribeEvents}. */
export interface IpcSubscribeEventsOptions {
  onEvent: DaemonEventHandler;
  onError?: ((error: Error) => void) | undefined;
  onConnected?: (() => void) | undefined;
  onStatus?: ((status: EventStreamStatus) => void) | undefined;
  signal?: AbortSignal | undefined;
  minBackoffMs?: number | undefined;
  maxBackoffMs?: number | undefined;
}

/** Options for {@link MxrIpcClient.events}. */
export type IpcStreamEventsOptions = Omit<IpcSubscribeEventsOptions, "onEvent">;

/** Input for {@link MxrIpcClient.uploadAttachment}. */
export interface IpcUploadAttachmentInput {
  draft: Schemas["Draft"];
  filename: string;
  mimeType: string;
  bytes: Uint8Array;
  resourceId?: string | undefined;
  contentId?: string | null | undefined;
  contentLocation?: string | null | undefined;
  chunkSizeBytes?: number | undefined;
}

/** Direct framed IPC client for the mxr daemon (`mxr-sdk/node`). */
export interface MxrIpcClient {
  readonly kind: "local" | "remote";
  readonly ownHost: boolean;
  readonly address: string;
  readonly workspace: WorkspaceOwner | undefined;
  readonly protocolVersion: number;
  readonly capabilities: readonly Schemas["RemoteCapability"][] | undefined;
  call(request: IpcRequest, options?: IpcCallOptions): Promise<ResponseData>;
  forWorkspace(workspace: WorkspaceOwner): MxrIpcClient;
  assertCurrent(): Promise<void>;
  subscribeEvents(options: IpcSubscribeEventsOptions): EventSubscription;
  events(options?: IpcStreamEventsOptions): AsyncIterable<DaemonEvent>;
  downloadAttachment(
    input: DownloadAttachmentInput,
    options?: DownloadAttachmentOptions,
  ): Promise<DownloadedAttachmentData>;
  uploadAttachment(
    input: IpcUploadAttachmentInput,
    options?: WorkflowCallOptions,
  ): Promise<Schemas["DraftAttachment"]>;
  previewArchive(
    input: PreviewArchiveInput,
    options?: WorkflowCallOptions,
  ): Promise<Schemas["ArchiveOperationData"]>;
  submitArchive(
    operation: Schemas["ArchiveOperationData"],
    options?: WorkflowCallOptions,
  ): Promise<Schemas["ArchiveOperationData"]>;
  waitForArchive(
    identity: Schemas["ArchiveIdentityData"],
    options?: WaitWorkflowOptions<Schemas["ArchiveOperationData"]>,
  ): Promise<Schemas["ArchiveOperationData"]>;
  waitForJob(
    jobId: string,
    options?: WaitWorkflowOptions<Schemas["JobData"]>,
  ): Promise<Schemas["JobData"]>;
  close(): Promise<void>;
}

const SAFE_READ_COMMANDS: ReadonlySet<string> = new Set([
  "Ping",
  "GetStatus",
  "GetDaemonIdentity",
  "GetRemoteReady",
  "GetArchiveWorkspace",
  "GetArchiveOperation",
  "PreviewArchive",
  "ListAccounts",
  "ListAccountsConfig",
  "DiscoverAccountSettings",
  "ListCompanionApps",
  "ListLabels",
  "SystemMailboxCounts",
  "ListCategories",
  "ListRules",
  "GetRule",
  "GetRuleForm",
  "DryRunRules",
  "ListEnvelopes",
  "ListEnvelopesByIds",
  "GetEnvelope",
  "GetBody",
  "ListBodies",
  "GetHeaders",
  "GetThread",
  "ListThreads",
  "Search",
  "Count",
  "SearchAggregation",
  "GetSyncStatus",
  "PreviewSyncAll",
  "ListJobs",
  "GetJob",
  "ListDrafts",
  "GetDraft",
  "ListDraftSyncStatuses",
  "GetDraftSyncStatus",
  "ListScheduledSends",
  "ListOrphanedDrafts",
  "GetSendOutcome",
  "GetAttachmentTransferMetadata",
  "ReadAttachmentChunk",
  "ReadInlineImage",
  "GetHtmlImageAssets",
  "ListSavedSearches",
  "ListSavedSearchUnreadCounts",
  "RunSavedSearch",
  "ListSnoozed",
  "ListReplyQueue",
  "ListSnippets",
  "ListSignatures",
  "ListSignatureDefaults",
  "GetSenderProfile",
  "ListSenders",
  "GetRelationshipProfile",
  "ListCommitments",
  "ListDeliveries",
  "GetDelivery",
  "ListTodos",
  "GetTodo",
  "GetTodoRunway",
  "GetTodoCatchup",
  "GetNow",
  "GetArrivals",
  "ListArrivals",
  "GetArrivalModes",
  "GetDesk",
  "ListPlace",
  "GetRail",
  "GetFreshness",
  "ListMessages",
  "GetPerson",
  "GetKeymap",
  "GetModeGuide",
  "GetUpdatesDigest",
  "ListEvents",
  "GetLogs",
  "GetDoctorReport",
  "GetEventChanges",
  "GetLlmStatus",
  "GetLlmConfig",
  "GetSemanticStatus",
  "GetRecoveryStatus",
  "ListInvites",
  "GetInvite",
  "ListCalendarEvents",
  "ExportCalendarIcs",
  "ListScreenerQueue",
  "ListScreenerDecisions",
  "PreviewSelection",
  "UndoPreview",
  "PreviewDraft",
  "PreviewDraftAttachment",
  "RemoteRead",
]);

function isSafeReadRequest(request: IpcRequest): boolean {
  if (request.cmd === "ExportRecords") return false;
  if (request.dry_run === true) return true;
  if (request.cmd === "RemoteRead" && request.request && typeof request.request === "object") {
    return isSafeReadRequest(request.request as IpcRequest);
  }
  return SAFE_READ_COMMANDS.has(request.cmd);
}

function isLoopbackHost(host: string): boolean {
  const normalized = host.replace(/^\[|\]$/g, "").toLowerCase();
  if (normalized === "localhost" || normalized === "::1") return true;
  if (isIP(normalized) === 4 && normalized.startsWith("127.")) return true;
  return false;
}

/** Parses a daemon IPC endpoint URI (`unix://`, `tcp://`, `wss://`, or raw socket path). */
export function parseIpcAddress(raw: string): ParsedIpcAddress {
  const trimmed = raw.trim();
  if (!trimmed) {
    throw new MxrError("IPC address must not be empty.", "invalid_ipc_address");
  }
  if (trimmed.startsWith("unix://")) {
    const socketPath = trimmed.slice("unix://".length);
    if (!socketPath) {
      throw new MxrError("unix:// address must include a socket path.", "invalid_ipc_address");
    }
    return { kind: "unix", path: socketPath };
  }
  if (trimmed.startsWith("tcp://")) {
    let parsed: URL;
    try {
      parsed = new URL(trimmed);
    } catch (error) {
      throw new MxrError(`Invalid tcp:// IPC address: ${trimmed}`, "invalid_ipc_address", {
        cause: error,
      });
    }
    if (!isLoopbackHost(parsed.hostname)) {
      throw new MxrError(
        `tcp:// IPC endpoints must use a loopback address, got "${parsed.hostname}".`,
        "invalid_ipc_address",
      );
    }
    const port = Number.parseInt(parsed.port, 10);
    if (!Number.isInteger(port) || port < 1 || port > 65_535) {
      throw new MxrError(`Invalid tcp:// port in ${trimmed}.`, "invalid_ipc_address");
    }
    return { kind: "tcp", host: parsed.hostname.replace(/^\[|\]$/g, ""), port };
  }
  if (trimmed.startsWith("wss://") || trimmed.startsWith("https://")) {
    let parsed: URL;
    try {
      parsed = new URL(trimmed);
    } catch (error) {
      throw new MxrError(`Invalid remote IPC address: ${trimmed}`, "invalid_ipc_address", {
        cause: error,
      });
    }
    if (parsed.username || parsed.password || parsed.search || parsed.hash) {
      throw new MxrError(
        "Remote IPC origin must not include credentials, query or fragment.",
        "invalid_ipc_address",
      );
    }
    const pathname = parsed.pathname === "/" ? "/api/v1/remote/ipc" : parsed.pathname;
    const origin = `https://${parsed.host}`;
    const url = `wss://${parsed.host}${pathname}`;
    return { kind: "wss", url, origin };
  }
  if (trimmed.includes("://")) {
    throw new MxrError(`Unsupported IPC scheme in "${trimmed}".`, "invalid_ipc_address");
  }
  return { kind: "unix", path: trimmed };
}

/** Returns candidate local daemon Unix socket paths for the given platform and profile options. */
export function defaultDaemonSocketPaths(options: LocalBridgeDiscoveryOptions = {}): string[] {
  const env = options.env ?? process.env;
  if (!options.configDir?.trim()) {
    const explicitSocket = env.MXR_SOCKET_PATH?.trim();
    if (explicitSocket) return [explicitSocket];
  }
  const platform = options.platform ?? process.platform;
  const home = options.homeDir ?? homedir();
  const instance = options.instance?.trim() || env.MXR_INSTANCE?.trim() || "mxr";
  const paths: string[] = [];

  if (!options.configDir?.trim()) {
    const dataDir = env.MXR_DATA_DIR?.trim();
    if (dataDir) {
      paths.push(join(dataDir, "mxr.sock"));
    }
  }
  if (options.configDir?.trim()) {
    paths.push(join(options.configDir.trim(), "mxr.sock"));
  }
  if (platform === "darwin") {
    paths.push(join(home, "Library", "Application Support", instance, "mxr.sock"));
  } else {
    const xdgRuntime = env.XDG_RUNTIME_DIR?.trim();
    if (xdgRuntime && isAbsolute(xdgRuntime)) {
      paths.push(join(xdgRuntime, instance, "mxr.sock"));
    }
    const xdgData = env.XDG_DATA_HOME?.trim();
    if (xdgData && isAbsolute(xdgData)) {
      paths.push(join(xdgData, instance, "mxr.sock"));
    }
    paths.push(join(home, ".local", "share", instance, "mxr.sock"));
  }
  const configDirs = defaultBridgeConfigDirs(options);
  for (const dir of configDirs) {
    const candidate = join(dir, "mxr.sock");
    if (!paths.includes(candidate)) paths.push(candidate);
  }
  return paths;
}

interface RawIpcMessage {
  id: number;
  source?: string;
  expected_workspace?: WorkspaceOwner | null;
  payload:
    | { type: "Request"; cmd: string; [key: string]: unknown }
    | {
        type: "Response";
        status: "Ok";
        data: ResponseData;
      }
    | {
        type: "Response";
        status: "Error";
        message: string;
        kind?: string;
        code?: string;
        retryable?: boolean;
        details?: unknown;
      }
    | ({ type: "Event" } & Record<string, unknown>);
}

interface ByteTransport {
  write(chunk: Uint8Array): Promise<void>;
  close(): void;
  onData(handler: (chunk: Uint8Array) => void): void;
  onClose(handler: (error?: Error) => void): void;
  readonly pipelinesDeclaration: boolean;
}

function wrapSocket(socket: Socket | TLSSocket, pipelinesDeclaration = false): ByteTransport {
  let closed = false;
  let closeHandler: ((error?: Error) => void) | undefined;
  let dataHandler: ((chunk: Uint8Array) => void) | undefined;
  let pendingError: Error | undefined;

  const notifyClose = (error?: Error) => {
    if (closed) return;
    closed = true;
    closeHandler?.(error ?? pendingError);
  };

  socket.on("data", (chunk: Buffer) => {
    dataHandler?.(chunk);
  });
  socket.on("error", (error: Error) => {
    pendingError = error;
    notifyClose(error);
  });
  socket.on("close", () => {
    notifyClose(pendingError);
  });

  return {
    pipelinesDeclaration,
    write(chunk) {
      return new Promise<void>((resolve, reject) => {
        if (closed || socket.destroyed) {
          reject(new BridgeNetworkError("IPC connection is closed."));
          return;
        }
        socket.write(chunk, (error) => {
          if (error) reject(new BridgeNetworkError(error.message, { cause: error }));
          else resolve();
        });
      });
    },
    close() {
      if (!socket.destroyed) {
        socket.destroy();
      }
    },
    onData(handler) {
      dataHandler = handler;
    },
    onClose(handler) {
      closeHandler = handler;
      if (closed) handler(pendingError);
    },
  };
}

function encodeWsFrame(opcode: number, payload: Uint8Array): Buffer {
  const mask = randomBytes(4);
  const length = payload.byteLength;
  let headerLength = 2;
  if (length >= 126 && length < 65_536) headerLength = 4;
  else if (length >= 65_536) headerLength = 10;

  const frame = Buffer.allocUnsafe(headerLength + 4 + length);
  frame[0] = 0x80 | (opcode & 0x0f);
  if (length < 126) {
    frame[1] = 0x80 | length;
  } else if (length < 65_536) {
    frame[1] = 0x80 | 126;
    frame.writeUInt16BE(length, 2);
  } else {
    frame[1] = 0x80 | 127;
    frame.writeBigUInt64BE(BigInt(length), 2);
  }
  mask.copy(frame, headerLength);
  for (let index = 0; index < length; index += 1) {
    frame[headerLength + 4 + index] = (payload[index] ?? 0) ^ (mask[index % 4] ?? 0);
  }
  return frame;
}

function connectWssTransport(
  urlString: string,
  auth: IpcRemoteAuth | undefined,
  tlsOptions: IpcTlsOptions | undefined,
  signal: AbortSignal | undefined,
): Promise<ByteTransport> {
  const parsed = new URL(urlString);
  const port = parsed.port ? Number.parseInt(parsed.port, 10) : 443;
  const key = randomBytes(16).toString("base64");
  const expectedAccept = createHash("sha1").update(`${key}${WS_GUID}`).digest("base64");

  return new Promise<ByteTransport>((resolve, reject) => {
    if (signal?.aborted) {
      reject(signal.reason ?? new DOMException("The operation was aborted.", "AbortError"));
      return;
    }

    const socket = tlsConnect({
      host: parsed.hostname,
      port,
      servername: tlsOptions?.servername ?? (isIP(parsed.hostname) ? undefined : parsed.hostname),
      ca: tlsOptions?.ca as string | Buffer | Array<string | Buffer> | undefined,
      rejectUnauthorized: tlsOptions?.rejectUnauthorized ?? true,
    });

    let settled = false;
    let handshakeBuffer = Buffer.alloc(0);

    const cleanupStartup = () => {
      signal?.removeEventListener("abort", onAbort);
    };

    const fail = (error: Error) => {
      if (settled) return;
      settled = true;
      cleanupStartup();
      socket.destroy();
      reject(error);
    };

    const onAbort = () => {
      fail(
        (signal?.reason instanceof Error
          ? signal.reason
          : new DOMException("The operation was aborted.", "AbortError")) as Error,
      );
    };
    signal?.addEventListener("abort", onAbort, { once: true });

    socket.once("error", (error) => {
      fail(new BridgeNetworkError(`Could not connect to ${urlString}: ${error.message}`, { cause: error }));
    });
    socket.once("close", () => {
      fail(new BridgeNetworkError(`Connection closed during WebSocket handshake with ${urlString}.`));
    });

    socket.once("secureConnect", () => {
      const headers = [
        `GET ${parsed.pathname}${parsed.search} HTTP/1.1`,
        `Host: ${parsed.host}`,
        "Upgrade: websocket",
        "Connection: Upgrade",
        `Sec-WebSocket-Key: ${key}`,
        "Sec-WebSocket-Version: 13",
      ];
      if (auth) {
        headers.push(`Authorization: Bearer ${auth.clientId}:${auth.mailSecret}`);
      }
      headers.push("", "");
      socket.write(headers.join("\r\n"));
    });

    const onHandshakeData = (chunk: Buffer) => {
      handshakeBuffer = Buffer.concat([handshakeBuffer, chunk]);
      const headerEnd = handshakeBuffer.indexOf("\r\n\r\n");
      if (headerEnd === -1) {
        if (handshakeBuffer.byteLength > 16_384) {
          fail(new BridgeNetworkError("WebSocket upgrade response headers exceeded limit."));
        }
        return;
      }
      socket.off("data", onHandshakeData);
      const headerText = handshakeBuffer.subarray(0, headerEnd).toString("latin1");
      const remainder = handshakeBuffer.subarray(headerEnd + 4);
      const lines = headerText.split("\r\n");
      const statusLine = lines[0] ?? "";
      const statusMatch = /^HTTP\/1\.1\s+(\d{3})\b/.exec(statusLine);
      const statusCode = statusMatch?.[1] ? Number.parseInt(statusMatch[1], 10) : 0;
      if (statusCode === 401 || statusCode === 403) {
        fail(
          new MxrConnectionError(
            "unauthorized",
            `Remote WebSocket IPC rejected credentials with HTTP ${statusCode}.`,
            "remote",
          ),
        );
        return;
      }
      if (statusCode !== 101) {
        fail(
          new BridgeNetworkError(
            `Expected HTTP 101 WebSocket upgrade from ${urlString}, received ${statusLine || "invalid response"}.`,
          ),
        );
        return;
      }
      const headerMap = new Map<string, string>();
      for (const line of lines.slice(1)) {
        const colon = line.indexOf(":");
        if (colon === -1) continue;
        const name = line.slice(0, colon).trim().toLowerCase();
        const value = line.slice(colon + 1).trim();
        headerMap.set(name, value);
      }
      if (headerMap.get("sec-websocket-accept") !== expectedAccept) {
        fail(new BridgeNetworkError("WebSocket upgrade failed Sec-WebSocket-Accept validation."));
        return;
      }
      const pipelinesDeclaration = headerMap.has(DECLARATION_PIPELINING_HEADER);

      settled = true;
      cleanupStartup();

      let closed = false;
      let wsBuffer = Buffer.alloc(0);
      let dataHandler: ((chunk: Uint8Array) => void) | undefined;
      let closeHandler: ((error?: Error) => void) | undefined;
      let pendingError: Error | undefined;
      const queuedPayloads: Uint8Array[] = [];

      const closeWith = (error?: Error) => {
        if (closed) return;
        closed = true;
        socket.destroy();
        closeHandler?.(error ?? pendingError);
      };

      const deliver = (bytes: Uint8Array) => {
        if (dataHandler) dataHandler(bytes);
        else queuedPayloads.push(bytes);
      };

      const drainFrames = () => {
        while (wsBuffer.byteLength >= 2) {
          const byte0 = wsBuffer[0] ?? 0;
          const byte1 = wsBuffer[1] ?? 0;
          const opcode = byte0 & 0x0f;
          const masked = (byte1 & 0x80) !== 0;
          let length = byte1 & 0x7f;
          let offset = 2;
          if (length === 126) {
            if (wsBuffer.byteLength < 4) return;
            length = wsBuffer.readUInt16BE(2);
            offset = 4;
          } else if (length === 127) {
            if (wsBuffer.byteLength < 10) return;
            const bigLen = wsBuffer.readBigUInt64BE(2);
            if (bigLen > BigInt(IPC_MAX_FRAME_BYTES + 4)) {
              closeWith(new MxrIpcError("WebSocket frame exceeded IPC size limit.", "frame_too_large"));
              return;
            }
            length = Number(bigLen);
            offset = 10;
          }
          if (length > IPC_MAX_FRAME_BYTES + 4) {
            closeWith(new MxrIpcError("WebSocket frame exceeded IPC size limit.", "frame_too_large"));
            return;
          }
          const maskLen = masked ? 4 : 0;
          if (wsBuffer.byteLength < offset + maskLen + length) return;
          let payload = Buffer.from(wsBuffer.subarray(offset + maskLen, offset + maskLen + length));
          if (masked) {
            const maskKey = wsBuffer.subarray(offset, offset + 4);
            for (let i = 0; i < payload.byteLength; i += 1) {
              payload[i] = (payload[i] ?? 0) ^ (maskKey[i % 4] ?? 0);
            }
          }
          wsBuffer = wsBuffer.subarray(offset + maskLen + length);
          if (opcode === 0x02 || opcode === 0x00) {
            deliver(payload);
          } else if (opcode === 0x09) {
            if (!closed && !socket.destroyed) {
              socket.write(encodeWsFrame(0x0a, payload));
            }
          } else if (opcode === 0x0a) {
            continue;
          } else if (opcode === 0x08) {
            closeWith();
            return;
          } else {
            closeWith(new MxrIpcError(`Unsupported WebSocket opcode ${opcode}.`, "invalid_frame"));
            return;
          }
        }
      };

      socket.on("data", (data: Buffer) => {
        wsBuffer = Buffer.concat([wsBuffer, data]);
        drainFrames();
      });
      socket.on("error", (error: Error) => {
        pendingError = error;
        closeWith(error);
      });
      socket.on("close", () => {
        closeWith(pendingError);
      });

      if (remainder.byteLength > 0) {
        wsBuffer = Buffer.concat([wsBuffer, remainder]);
        drainFrames();
      }

      resolve({
        pipelinesDeclaration,
        write(payload) {
          return new Promise<void>((res, rej) => {
            if (closed || socket.destroyed) {
              rej(new BridgeNetworkError("Remote WebSocket IPC connection is closed."));
              return;
            }
            socket.write(encodeWsFrame(0x02, payload), (error) => {
              if (error) rej(new BridgeNetworkError(error.message, { cause: error }));
              else res();
            });
          });
        },
        close() {
          if (!closed && !socket.destroyed) {
            try {
              socket.write(encodeWsFrame(0x08, new Uint8Array(0)));
            } catch {
              socket.destroy();
            }
          }
          closeWith();
        },
        onData(handler) {
          dataHandler = handler;
          while (queuedPayloads.length > 0) {
            const next = queuedPayloads.shift();
            if (next) handler(next);
          }
        },
        onClose(handler) {
          closeHandler = handler;
          if (closed) handler(pendingError);
        },
      });
    };

    socket.on("data", onHandshakeData);
  });
}

function connectRawTransport(
  target: ParsedIpcAddress,
  remoteAuth: IpcRemoteAuth | undefined,
  tlsOptions: IpcTlsOptions | undefined,
  signal: AbortSignal | undefined,
): Promise<ByteTransport> {
  if (target.kind === "wss") {
    return connectWssTransport(target.url, remoteAuth, tlsOptions, signal);
  }
  return new Promise<ByteTransport>((resolve, reject) => {
    if (signal?.aborted) {
      reject(signal.reason ?? new DOMException("The operation was aborted.", "AbortError"));
      return;
    }
    const socket =
      target.kind === "unix"
        ? createConnection({ path: target.path })
        : createConnection({ host: target.host, port: target.port });

    let settled = false;
    const onAbort = () => {
      if (settled) return;
      settled = true;
      socket.destroy();
      reject(signal?.reason ?? new DOMException("The operation was aborted.", "AbortError"));
    };
    signal?.addEventListener("abort", onAbort, { once: true });

    socket.once("connect", () => {
      if (settled) return;
      settled = true;
      signal?.removeEventListener("abort", onAbort);
      resolve(wrapSocket(socket, false));
    });
    socket.once("error", (error) => {
      if (settled) return;
      settled = true;
      signal?.removeEventListener("abort", onAbort);
      socket.destroy();
      const where = target.kind === "unix" ? target.path : `${target.host}:${target.port}`;
      reject(
        new BridgeNetworkError(`Could not connect to daemon IPC at ${where}: ${error.message}`, {
          cause: error,
        }),
      );
    });
  });
}

class FramedIpcLink {
  private readonly transport: ByteTransport;
  private buffer = Buffer.alloc(0);
  private closed = false;
  private closeError: Error | undefined;
  private readonly frameQueue: RawIpcMessage[] = [];
  private readonly frameWaiters: Array<{
    resolve: (msg: RawIpcMessage) => void;
    reject: (error: Error) => void;
  }> = [];
  private idleEventHandler: ((event: DaemonEvent) => void) | undefined;
  private disconnectHandler: ((error: Error) => void) | undefined;
  private requestActive = false;

  constructor(transport: ByteTransport) {
    this.transport = transport;
    this.transport.onData((chunk) => this.handleChunk(chunk));
    this.transport.onClose((error) => this.handleClose(error));
  }

  get pipelinesDeclaration(): boolean {
    return this.transport.pipelinesDeclaration;
  }

  get isClosed(): boolean {
    return this.closed;
  }

  setHandlers(
    onEvent: (event: DaemonEvent) => void,
    onDisconnect: (error: Error) => void,
  ): void {
    this.idleEventHandler = onEvent;
    this.disconnectHandler = onDisconnect;
    this.flushIdleEvents();
  }

  setRequestActive(active: boolean): void {
    this.requestActive = active;
    if (!active) {
      this.flushIdleEvents();
    }
  }

  private flushIdleEvents(): void {
    if (this.requestActive || !this.idleEventHandler || this.frameWaiters.length > 0) return;
    while (!this.requestActive && this.frameQueue.length > 0 && this.frameWaiters.length === 0) {
      const head = this.frameQueue[0];
      if (!head || head.payload.type !== "Event") break;
      this.frameQueue.shift();
      const normalized = normalizeIpcEventPayload(head.payload);
      if (normalized) this.idleEventHandler(normalized);
    }
  }

  private handleChunk(chunk: Uint8Array): void {
    if (this.closed) return;
    this.buffer = Buffer.concat([this.buffer, Buffer.from(chunk.buffer, chunk.byteOffset, chunk.byteLength)]);
    while (this.buffer.byteLength >= 4) {
      const frameLen = this.buffer.readUInt32BE(0);
      if (frameLen === 0 || frameLen > IPC_MAX_FRAME_BYTES) {
        this.failAndClose(
          new MxrIpcError(`IPC frame length ${frameLen} is out of bounds.`, "invalid_frame"),
        );
        return;
      }
      if (this.buffer.byteLength < 4 + frameLen) return;
      const body = this.buffer.subarray(4, 4 + frameLen).toString("utf8");
      this.buffer = this.buffer.subarray(4 + frameLen);
      let parsed: RawIpcMessage;
      try {
        parsed = JSON.parse(body) as RawIpcMessage;
      } catch (error) {
        this.failAndClose(
          new MxrIpcError("Daemon sent malformed JSON IPC frame.", "invalid_frame", { cause: error }),
        );
        return;
      }
      if (!parsed || typeof parsed !== "object" || !parsed.payload || typeof parsed.payload !== "object") {
        this.failAndClose(new MxrIpcError("Daemon sent malformed IPC envelope.", "invalid_frame"));
        return;
      }
      const waiter = this.frameWaiters.shift();
      if (waiter) {
        waiter.resolve(parsed);
      } else if (!this.requestActive && parsed.payload.type === "Event" && this.idleEventHandler) {
        const normalized = normalizeIpcEventPayload(parsed.payload);
        if (normalized) this.idleEventHandler(normalized);
      } else {
        this.frameQueue.push(parsed);
      }
    }
  }

  private failAndClose(error: Error): void {
    this.transport.close();
    this.handleClose(error);
  }

  private handleClose(error?: Error): void {
    if (this.closed) return;
    this.closed = true;
    const normalized =
      error instanceof MxrError
        ? error
        : new BridgeNetworkError(error?.message ?? "IPC connection closed.", { cause: error });
    this.closeError = normalized;
    while (this.frameWaiters.length > 0) {
      this.frameWaiters.shift()?.reject(normalized);
    }
    this.disconnectHandler?.(normalized);
  }

  async send(message: RawIpcMessage): Promise<void> {
    if (this.closed) {
      throw this.closeError ?? new BridgeNetworkError("IPC connection closed.");
    }
    const jsonBytes = Buffer.from(JSON.stringify(message), "utf8");
    if (jsonBytes.byteLength > IPC_MAX_FRAME_BYTES) {
      throw new MxrIpcError(
        `Outgoing IPC frame (${jsonBytes.byteLength} bytes) exceeds 16 MiB limit.`,
        "frame_too_large",
      );
    }
    const frame = Buffer.allocUnsafe(4 + jsonBytes.byteLength);
    frame.writeUInt32BE(jsonBytes.byteLength, 0);
    jsonBytes.copy(frame, 4);
    await this.transport.write(frame);
  }

  nextFrame(timeoutMs?: number, signal?: AbortSignal): Promise<RawIpcMessage> {
    if (signal?.aborted) {
      return Promise.reject(
        signal.reason ?? new DOMException("The operation was aborted.", "AbortError"),
      );
    }
    const queued = this.frameQueue.shift();
    if (queued) return Promise.resolve(queued);
    if (this.closed) {
      return Promise.reject(this.closeError ?? new BridgeNetworkError("IPC connection closed."));
    }
    return new Promise<RawIpcMessage>((resolve, reject) => {
      let timer: ReturnType<typeof setTimeout> | undefined;
      const waiter = {
        resolve: (msg: RawIpcMessage) => {
          cleanup();
          resolve(msg);
        },
        reject: (err: Error) => {
          cleanup();
          reject(err);
        },
      };
      const onAbort = () => {
        removeWaiter();
        cleanup();
        reject(signal?.reason ?? new DOMException("The operation was aborted.", "AbortError"));
      };
      const removeWaiter = () => {
        const idx = this.frameWaiters.indexOf(waiter);
        if (idx >= 0) this.frameWaiters.splice(idx, 1);
      };
      const cleanup = () => {
        if (timer !== undefined) clearTimeout(timer);
        signal?.removeEventListener("abort", onAbort);
      };
      if (timeoutMs !== undefined && timeoutMs > 0) {
        timer = setTimeout(() => {
          removeWaiter();
          cleanup();
          reject(new BridgeTimeoutError(timeoutMs));
        }, timeoutMs);
      }
      signal?.addEventListener("abort", onAbort, { once: true });
      this.frameWaiters.push(waiter);
    });
  }

  close(): void {
    this.closed = true;
    this.transport.close();
    while (this.frameWaiters.length > 0) {
      this.frameWaiters.shift()?.reject(new BridgeNetworkError("IPC connection closed."));
    }
  }
}

function normalizeIpcEventPayload(payload: Record<string, unknown>): DaemonEvent | undefined {
  const copy: Record<string, unknown> = { ...payload };
  delete copy.type;
  return normalizeDaemonEvent(copy);
}

interface SelectedRemoteState {
  origin: string;
  clientId: string;
  hostId: string;
  workspace: WorkspaceOwner;
  capabilities: string[];
  mailSecret: string;
}

interface SavedConnectionState {
  generation: number;
  selected?: SelectedRemoteState;
}

function parseSavedSelected(raw: unknown): SelectedRemoteState {
  const invalid = () =>
    new MxrConnectionError(
      "invalid_connection_state",
      `Saved mxr connection state in ${STATE_FILE} is invalid.`,
      "remote",
    );
  if (typeof raw !== "object" || raw === null) throw invalid();
  const fields = new Map<string, unknown>(Object.entries(raw));
  const text = (name: string, fallback?: string): string => {
    const value = fields.get(name) ?? fallback;
    if (typeof value !== "string") throw invalid();
    return value.trim();
  };
  const clientId = text("client_id");
  const mailSecret = text("mail_secret");
  if (!clientId || clientId.includes(":") || !/^[0-9a-f]{64}$/.test(mailSecret)) {
    throw invalid();
  }
  const parsed = parseIpcAddress(text("origin"));
  if (parsed.kind !== "wss") throw invalid();
  const capabilities = fields.get("capabilities") ?? ["mail_read"];
  if (
    !Array.isArray(capabilities) ||
    !capabilities.every((grant): grant is string => typeof grant === "string" && !!grant.trim())
  ) {
    throw invalid();
  }
  return {
    origin: parsed.origin,
    clientId,
    hostId: text("host_id", ""),
    workspace: {
      workspace_id: text("workspace_id", ""),
      recovery_generation: text("recovery_generation", ""),
    },
    capabilities: capabilities.map((grant) => grant.trim()),
    mailSecret,
  };
}

async function readSavedConnectionState(dir: string): Promise<SavedConnectionState> {
  const filePath = join(dir, STATE_FILE);
  let raw: string;
  try {
    const handle = await open(filePath, fsConstants.O_RDONLY | (fsConstants.O_NOFOLLOW ?? 0));
    try {
      raw = await handle.readFile("utf8");
    } finally {
      await handle.close();
    }
  } catch (error) {
    if (error instanceof Error && "code" in error && error.code === "ENOENT") {
      return { generation: 0 };
    }
    throw new MxrConnectionError(
      "invalid_connection_state",
      `Could not read ${filePath}.`,
      "remote",
      { cause: error },
    );
  }
  const state = parseJsonObject(raw);
  const generation = state?.generation ?? 0;
  if (!state || typeof generation !== "number" || !Number.isInteger(generation) || generation < 0) {
    throw new MxrConnectionError(
      "invalid_connection_state",
      `Saved mxr connection state in ${STATE_FILE} is invalid.`,
      "remote",
    );
  }
  return state.selected == null
    ? { generation }
    : { generation, selected: parseSavedSelected(state.selected) };
}

function mapDaemonError(
  payload: Extract<RawIpcMessage["payload"], { type: "Response"; status: "Error" }>,
  expectedWorkspace?: WorkspaceOwner,
): Error {
  const code = payload.code || payload.kind || "daemon_error";
  if (code === "workspace_conflict") {
    return new WorkspaceConflictError(payload.message, expectedWorkspace);
  }
  return new MxrIpcError(payload.message, code, {
    kind: payload.kind,
    retryable: payload.retryable ?? false,
    details: payload.details,
  });
}

async function performHandshake(
  target: ParsedIpcAddress,
  options: {
    clientKind: IpcClientKind;
    token?: string;
    remoteAuth?: IpcRemoteAuth;
    tls?: IpcTlsOptions;
    localReadsOnly: boolean;
    selectedRemote?: SelectedRemoteState;
    signal?: AbortSignal;
    timeoutMs: number;
  },
): Promise<{
  link: FramedIpcLink;
  protocolVersion: number;
  workspace: WorkspaceOwner | undefined;
  capabilities: readonly Schemas["RemoteCapability"][] | undefined;
}> {
  const transport = await connectRawTransport(
    target,
    options.remoteAuth,
    options.tls,
    options.signal,
  );
  const link = new FramedIpcLink(transport);
  let nextId = 1;

  const setupExchange = async (
    id: number,
    request: IpcRequest,
  ): Promise<ResponseData> => {
    await link.send({
      id,
      source: options.clientKind,
      payload: { type: "Request", ...request },
    });
    for (;;) {
      const frame = await link.nextFrame(options.timeoutMs, options.signal);
      if (frame.payload.type === "Event") {
        if (id === 0) {
          throw new MxrIpcError(
            "Daemon emitted an event before handshake completed.",
            "unexpected_frame",
          );
        }
        continue;
      }
      if (frame.payload.type !== "Response" || frame.id !== id) {
        throw new MxrIpcError(
          `Unexpected IPC frame (id ${frame.id}) while awaiting response ${id}.`,
          "unexpected_frame",
        );
      }
      if (frame.payload.status === "Error") {
        throw mapDaemonError(frame.payload);
      }
      return frame.payload.data;
    }
  };

  try {
    if (target.kind === "tcp" && options.token) {
      const authData = await setupExchange(0, { cmd: "Authenticate", token: options.token });
      if (authData.kind !== "Authenticated") {
        throw new MxrIpcError("Unexpected Authenticate response from daemon.", "unexpected_reply");
      }
    }

    const declData = await setupExchange(0, {
      cmd: "DeclareClient",
      kind: options.clientKind,
      protocol_version: PROTOCOL_VERSION,
    });
    if (declData.kind !== "Ack") {
      throw new MxrIpcError("Unexpected DeclareClient response from daemon.", "unexpected_reply");
    }

    if (options.localReadsOnly) {
      const limitData = await setupExchange(nextId++, { cmd: "RestrictToLocalReads" });
      if (limitData.kind !== "Ack") {
        throw new MxrIpcError(
          "Daemon did not acknowledge RestrictToLocalReads.",
          "unexpected_reply",
        );
      }
    }

    if (target.kind === "wss" && options.selectedRemote) {
      const ready = await setupExchange(nextId++, { cmd: "GetRemoteReady" });
      if (ready.kind !== "RemoteReady") {
        throw new MxrConnectionError(
          "remote_incompatible",
          "Remote daemon did not return a RemoteReady response.",
          "remote",
          { baseUrl: target.origin },
        );
      }
      const remoteMin = ready.min_protocol_version ?? ready.protocol_version;
      if (!isProtocolCompatible(ready.protocol_version, remoteMin)) {
        throw new ProtocolMismatchError(
          ready.protocol_version,
          remoteMin,
          PROTOCOL_VERSION,
          MIN_PROTOCOL_VERSION,
        );
      }
      if (!ready.accepting_mail) {
        throw new MxrConnectionError(
          "remote_stopping",
          `The remote mxr host at ${target.origin} is stopping.`,
          "remote",
          { baseUrl: target.origin },
        );
      }
      const ws = parseWorkspace(ready.workspace);
      const expected = options.selectedRemote.workspace;
      const matchesWs =
        ws !== undefined &&
        (!expected.workspace_id || ws.workspace_id === expected.workspace_id) &&
        (!expected.recovery_generation || ws.recovery_generation === expected.recovery_generation);
      const grantedCaps = ready.capabilities ?? [];
      if (
        !matchesWs ||
        ready.client_id !== options.selectedRemote.clientId ||
        (options.selectedRemote.hostId && ready.host_id !== options.selectedRemote.hostId) ||
        !options.selectedRemote.capabilities.every((grant) =>
          grantedCaps.includes(grant as Schemas["RemoteCapability"]),
        )
      ) {
        throw new MxrConnectionError(
          "remote_mismatch",
          "Remote host identity, workspace or grants do not match the saved pairing.",
          "remote",
          { baseUrl: target.origin },
        );
      }
      return {
        link,
        protocolVersion: ready.protocol_version,
        workspace: ws,
        capabilities: ready.capabilities,
      };
    }

    let protocolVersion: number | undefined;
    try {
      const identity = await setupExchange(nextId++, { cmd: "GetDaemonIdentity" });
      if (identity.kind === "DaemonIdentity") {
        protocolVersion = identity.protocol_version;
      } else if (identity.kind === "Status") {
        protocolVersion = identity.protocol_version;
      }
    } catch {
      const status = await setupExchange(nextId++, { cmd: "GetStatus" });
      if (status.kind === "Status") {
        protocolVersion = status.protocol_version;
      }
    }

    if (protocolVersion === undefined || !Number.isInteger(protocolVersion)) {
      throw new ProtocolMismatchError(
        -1,
        -1,
        PROTOCOL_VERSION,
        MIN_PROTOCOL_VERSION,
        "Daemon did not report a valid IPC protocol version.",
      );
    }
    if (!isProtocolCompatible(protocolVersion, protocolVersion)) {
      throw new ProtocolMismatchError(
        protocolVersion,
        protocolVersion,
        PROTOCOL_VERSION,
        MIN_PROTOCOL_VERSION,
      );
    }

    let workspace: WorkspaceOwner | undefined;
    try {
      const wsData = await setupExchange(nextId++, { cmd: "GetArchiveWorkspace" });
      if (wsData.kind === "ArchiveWorkspace") {
        workspace = parseWorkspace(wsData.workspace);
      }
    } catch {
      workspace = undefined;
    }

    return {
      link,
      protocolVersion,
      workspace,
      capabilities: undefined,
    };
  } catch (error) {
    link.close();
    throw error;
  }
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

function isDisconnectError(error: unknown): boolean {
  return error instanceof BridgeNetworkError;
}

interface IpcSubscriber {
  onEvent: DaemonEventHandler;
  onError?: ((error: Error) => void) | undefined;
  onConnected?: (() => void) | undefined;
  onStatus?: ((status: EventStreamStatus) => void) | undefined;
  minBackoffMs: number;
  maxBackoffMs: number;
  closed: boolean;
  resolveDone: () => void;
}

/**
 * Connects directly to the mxr daemon over framed IPC (Unix domain socket, loopback TCP, or paired `wss://`).
 * Follows `client-connection.json` own-host and remote selection when no explicit address is supplied.
 */
export async function connectMxrIpc(options: ConnectMxrIpcOptions = {}): Promise<MxrIpcClient> {
  options.signal?.throwIfAborted();
  const env = options.env ?? process.env;
  const clientKind: IpcClientKind = options.clientKind ?? "script";
  const localReadsOnly = options.localReadsOnly ?? false;
  const defaultTimeoutMs = options.timeoutMs ?? DEFAULT_IPC_TIMEOUT_MS;
  const maxReadRetries = options.maxReadRetries ?? 1;

  const discoveryOptions: LocalBridgeDiscoveryOptions = {
    configDir: options.configDir,
    bridgePortPath: options.bridgePortPath,
    bridgeTokenPath: options.bridgeTokenPath,
    instance: options.instance,
    env: options.env,
    platform: options.platform,
    homeDir: options.homeDir,
    strictPermissions: options.strictPermissions,
  };

  const explicitAddrRaw =
    options.address?.trim() ||
    options.socketPath?.trim() ||
    (!options.configDir?.trim() ? env.MXR_DAEMON_ADDR?.trim() : undefined);

  let kind: "local" | "remote" = "local";
  let ownHost = false;
  let target: ParsedIpcAddress;
  let remoteAuth = options.remoteAuth;
  let selectedRemote: SelectedRemoteState | undefined;
  let assertCurrent: () => Promise<void> = async () => {};

  if (explicitAddrRaw) {
    target = parseIpcAddress(explicitAddrRaw);
    kind = target.kind === "wss" ? "remote" : "local";
  } else {
    const stateDir = defaultBridgeConfigDirs(discoveryOptions)[0] ?? "";
    const initialState = await readSavedConnectionState(stateDir);
    assertCurrent = async () => {
      const current = await readSavedConnectionState(stateDir);
      if (JSON.stringify(current) === JSON.stringify(initialState)) return;
      throw new MxrConnectionError(
        "selection_changed",
        "The selected mxr mailbox changed. Connect again to use the new one.",
        initialState.selected ? "remote" : "local",
      );
    };

    const socketCandidates = defaultDaemonSocketPaths(discoveryOptions);
    const localSocketPath = socketCandidates[0] ?? join(stateDir, "mxr.sock");

    if (initialState.selected) {
      const selected = initialState.selected;
      let matchedOwnHost = false;
      if (selected.hostId && parseWorkspace(selected.workspace)) {
        const probeSignal = options.signal
          ? AbortSignal.any([options.signal, AbortSignal.timeout(OWN_HOST_PROBE_TIMEOUT_MS)])
          : AbortSignal.timeout(OWN_HOST_PROBE_TIMEOUT_MS);
        try {
          const probe = await performHandshake(
            { kind: "unix", path: localSocketPath },
            {
              clientKind,
              localReadsOnly: false,
              signal: probeSignal,
              timeoutMs: OWN_HOST_PROBE_TIMEOUT_MS,
            },
          );
          probe.link.close();
          if (probe.workspace && sameWorkspaceOwner(probe.workspace, selected.workspace)) {
            matchedOwnHost = true;
          }
        } catch (error) {
          options.signal?.throwIfAborted();
          if (isMxrConnectionError(error) && error.code === "selection_changed") throw error;
        }
      }
      if (matchedOwnHost) {
        kind = "local";
        ownHost = true;
        target = { kind: "unix", path: localSocketPath };
      } else {
        kind = "remote";
        ownHost = false;
        selectedRemote = selected;
        remoteAuth = { clientId: selected.clientId, mailSecret: selected.mailSecret };
        target = parseIpcAddress(selected.origin);
      }
    } else {
      kind = "local";
      ownHost = false;
      target = { kind: "unix", path: localSocketPath };
    }
  }

  const resolvedToken =
    options.token ?? (target.kind === "tcp" ? env.MXR_DAEMON_TOKEN?.trim() : undefined);

  const openSessionLink = async (signal?: AbortSignal) => {
    await assertCurrent();
    const opened = await performHandshake(target, {
      clientKind,
      token: resolvedToken,
      remoteAuth,
      tls: options.tls,
      localReadsOnly,
      selectedRemote,
      signal,
      timeoutMs: Math.min(defaultTimeoutMs || HANDSHAKE_TIMEOUT_MS, HANDSHAKE_TIMEOUT_MS),
    });
    await assertCurrent();
    return opened;
  };

  const initial = await openSessionLink(options.signal);
  let link: FramedIpcLink | undefined;
  const sessionProtocolVersion = initial.protocolVersion;
  const sessionCapabilities = initial.capabilities;
  let sessionWorkspace = options.workspace ?? initial.workspace;
  let nextCorrelationId = 10;
  let closed = false;
  const closeController = new AbortController();
  let chain: Promise<void> = Promise.resolve();
  const subscribers = new Set<IpcSubscriber>();
  let reconnectPromise: Promise<void> | undefined;

  const addressLabel =
    target.kind === "unix"
      ? `unix://${target.path}`
      : target.kind === "tcp"
        ? `tcp://${target.host}:${target.port}`
        : target.url;

  const emitToSubscribers = (event: DaemonEvent) => {
    for (const sub of [...subscribers]) {
      if (sub.closed) continue;
      try {
        sub.onEvent(event);
      } catch (error) {
        sub.onError?.(error instanceof Error ? error : new Error(String(error)));
      }
    }
  };

  const notifyStatus = (status: EventStreamStatus) => {
    for (const sub of [...subscribers]) {
      if (sub.closed) continue;
      sub.onStatus?.(status);
      if (status.state === "connected") {
        sub.onConnected?.();
      }
    }
  };

  const terminateSubscribers = (error: Error) => {
    for (const sub of [...subscribers]) {
      if (sub.closed) continue;
      sub.closed = true;
      subscribers.delete(sub);
      sub.onError?.(error);
      sub.onStatus?.({ state: "closed", error });
      sub.resolveDone();
    }
  };

  const scheduleReconnect = () => {
    if (closed || subscribers.size === 0 || reconnectPromise) return;
    reconnectPromise = (async () => {
      let attempt = 0;
      while (!closed && subscribers.size > 0 && (!link || link.isClosed)) {
        const minBackoff = Math.min(...[...subscribers].map((s) => s.minBackoffMs));
        const maxBackoff = Math.max(...[...subscribers].map((s) => s.maxBackoffMs));
        const delay = Math.min(maxBackoff, minBackoff * 2 ** Math.min(attempt, 6));
        attempt += 1;
        await sleepAbortable(delay, closeController.signal).catch(() => {});
        if (closed || subscribers.size === 0) break;
        try {
          await assertCurrent();
          const reopened = await openSessionLink(closeController.signal);
          attachLink(reopened.link);
          notifyStatus({ state: "connected" });
          break;
        } catch (error) {
          const normalized = error instanceof Error ? error : new Error(String(error));
          if (isMxrConnectionError(normalized) && normalized.code === "selection_changed") {
            terminateSubscribers(normalized);
            break;
          }
          notifyStatus({ state: "reconnecting", error: normalized });
        }
      }
    })().finally(() => {
      reconnectPromise = undefined;
    });
  };

  const attachLink = (fresh: FramedIpcLink) => {
    if (link && link !== fresh) link.close();
    link = fresh;
    fresh.setHandlers(
      (event) => {
        emitToSubscribers(event);
      },
      (error) => {
        if (closed) return;
        if (link === fresh) {
          link = undefined;
        }
        notifyStatus({ state: "reconnecting", error });
        scheduleReconnect();
      },
    );
  };

  attachLink(initial.link);

  const ensureConnected = async (signal?: AbortSignal): Promise<FramedIpcLink> => {
    if (closed) {
      throw new MxrError("IPC client is closed.", "session_ended");
    }
    await assertCurrent();
    if (link && !link.isClosed) return link;
    const reopened = await openSessionLink(signal);
    attachLink(reopened.link);
    notifyStatus({ state: "connected" });
    return reopened.link;
  };

  const executeOnce = async (
    request: IpcRequest,
    expectedWorkspace: WorkspaceOwner | undefined,
    timeoutMs: number,
    signal: AbortSignal | undefined,
  ): Promise<ResponseData> => {
    const activeLink = await ensureConnected(signal);
    const id = nextCorrelationId;
    nextCorrelationId += 1;
    const envelope: RawIpcMessage = {
      id,
      source: clientKind,
      ...(expectedWorkspace ? { expected_workspace: expectedWorkspace } : {}),
      payload: { type: "Request", ...request },
    };

    activeLink.setRequestActive(true);
    try {
      await activeLink.send(envelope);
      for (;;) {
        const frame = await activeLink.nextFrame(timeoutMs, signal);
        if (frame.payload.type === "Event") {
          const normalized = normalizeIpcEventPayload(frame.payload);
          if (normalized) emitToSubscribers(normalized);
          continue;
        }
        if (frame.payload.type !== "Response" || frame.id !== id) {
          activeLink.close();
          if (link === activeLink) link = undefined;
          throw new MxrIpcError(
            `Unexpected IPC frame (id ${frame.id}) while awaiting response ${id}.`,
            "unexpected_frame",
          );
        }
        if (frame.payload.status === "Error") {
          throw mapDaemonError(frame.payload, expectedWorkspace);
        }
        return frame.payload.data;
      }
    } catch (error) {
      if (error instanceof BridgeTimeoutError || isAbortError(error)) {
        activeLink.close();
        if (link === activeLink) link = undefined;
      }
      throw error;
    } finally {
      activeLink.setRequestActive(false);
    }
  };

  const runSerialized = <T>(work: () => Promise<T>): Promise<T> => {
    const next = chain.then(work, work);
    chain = next.then(
      () => undefined,
      () => undefined,
    );
    return next;
  };

  const makeView = (pinnedWorkspace: WorkspaceOwner | undefined): MxrIpcClient => {
    const view: MxrIpcClient = {
      kind,
      ownHost,
      address: addressLabel,
      get workspace() {
        return pinnedWorkspace ?? sessionWorkspace;
      },
      protocolVersion: sessionProtocolVersion,
      capabilities: sessionCapabilities,
      assertCurrent,
      forWorkspace(workspace) {
        return makeView(workspace);
      },
      call(request, callOptions = {}) {
        callOptions.signal?.throwIfAborted();
        return runSerialized(async () => {
          await assertCurrent();
          const expectedWorkspace = callOptions.workspace ?? pinnedWorkspace ?? sessionWorkspace;
          const timeoutMs = callOptions.timeoutMs ?? defaultTimeoutMs;
          const safeRead = isSafeReadRequest(request);
          const allowRetry =
            callOptions.retry === false
              ? false
              : callOptions.retry === true
                ? true
                : safeRead;
          const maxAttempts = allowRetry ? 1 + maxReadRetries : 1;

          if (expectedWorkspace && request.cmd !== "GetArchiveWorkspace" && request.cmd !== "GetDaemonIdentity" && request.cmd !== "GetStatus" && request.cmd !== "Ping") {
            const observed = await executeOnce(
              { cmd: "GetArchiveWorkspace" },
              undefined,
              timeoutMs,
              callOptions.signal,
            ).catch(() => undefined);
            if (observed && observed.kind === "ArchiveWorkspace") {
              const actual = parseWorkspace(observed.workspace);
              if (actual && !sameWorkspaceOwner(actual, expectedWorkspace)) {
                throw new WorkspaceConflictError(
                  "Daemon workspace changed from the pinned workspace.",
                  expectedWorkspace,
                  actual,
                );
              }
            }
          }

          let lastError: unknown;
          for (let attempt = 0; attempt < maxAttempts; attempt += 1) {
            try {
              return await executeOnce(request, expectedWorkspace, timeoutMs, callOptions.signal);
            } catch (error) {
              lastError = error;
              if (
                attempt + 1 < maxAttempts &&
                !callOptions.signal?.aborted &&
                !isAbortError(error) &&
                isDisconnectError(error)
              ) {
                link?.close();
                link = undefined;
                continue;
              }
              throw error;
            }
          }
          throw lastError;
        });
      },
      subscribeEvents(subOptions) {
        let resolveDone: () => void = () => {};
        const done = new Promise<void>((resolve) => {
          resolveDone = resolve;
        });
        const subscriber: IpcSubscriber = {
          onEvent: subOptions.onEvent,
          onError: subOptions.onError,
          onConnected: subOptions.onConnected,
          onStatus: subOptions.onStatus,
          minBackoffMs: subOptions.minBackoffMs ?? 50,
          maxBackoffMs: subOptions.maxBackoffMs ?? 1_000,
          closed: false,
          resolveDone,
        };
        subscribers.add(subscriber);

        const closeSub = () => {
          if (subscriber.closed) return;
          subscriber.closed = true;
          subscribers.delete(subscriber);
          subOptions.signal?.removeEventListener("abort", closeSub);
          subscriber.onStatus?.({ state: "closed" });
          resolveDone();
        };

        if (subOptions.signal?.aborted || closed) {
          closeSub();
        } else {
          subOptions.signal?.addEventListener("abort", closeSub, { once: true });
          if (link && !link.isClosed) {
            subscriber.onStatus?.({ state: "connected" });
            subscriber.onConnected?.();
          } else {
            subscriber.onStatus?.({ state: "connecting" });
            scheduleReconnect();
          }
        }

        return {
          close: closeSub,
          reconnect() {
            if (subscriber.closed) return;
            link?.close();
            link = undefined;
            scheduleReconnect();
          },
          pause() {},
          resume() {
            if (!subscriber.closed && (!link || link.isClosed)) {
              scheduleReconnect();
            }
          },
          done,
        };
      },
      events(streamOptions = {}) {
        return {
          [Symbol.asyncIterator]() {
            const queue: DaemonEvent[] = [];
            let terminalError: Error | undefined;
            let ended = false;
            let waiting:
              | {
                  resolve: (result: IteratorResult<DaemonEvent>) => void;
                  reject: (error: unknown) => void;
                }
              | undefined;

            const flush = () => {
              if (!waiting) return;
              if (queue.length > 0) {
                const nextEvent = queue.shift()!;
                const current = waiting;
                waiting = undefined;
                current.resolve({ value: nextEvent, done: false });
              } else if (terminalError) {
                const err = terminalError;
                terminalError = undefined;
                const current = waiting;
                waiting = undefined;
                current.reject(err);
              } else if (ended) {
                const current = waiting;
                waiting = undefined;
                current.resolve({ value: undefined, done: true });
              }
            };

            const subscription = view.subscribeEvents({
              ...streamOptions,
              onEvent(event) {
                queue.push(event);
                flush();
              },
              onError(error) {
                streamOptions.onError?.(error);
                if (isMxrConnectionError(error) && error.code === "selection_changed") {
                  terminalError = error;
                  ended = true;
                  flush();
                }
              },
            });
            subscription.done.then(() => {
              ended = true;
              flush();
            });

            return {
              next() {
                if (queue.length > 0) {
                  return Promise.resolve({ value: queue.shift()!, done: false });
                }
                if (terminalError) {
                  const err = terminalError;
                  terminalError = undefined;
                  return Promise.reject(err);
                }
                if (ended) {
                  return Promise.resolve({ value: undefined, done: true });
                }
                return new Promise<IteratorResult<DaemonEvent>>((resolve, reject) => {
                  waiting = { resolve, reject };
                });
              },
              return() {
                subscription.close();
                ended = true;
                return Promise.resolve({ value: undefined, done: true });
              },
            };
          },
        };
      },
      async downloadAttachment(input, downloadOptions = {}) {
        downloadOptions.signal?.throwIfAborted();
        const metaReply = expectReply(
          await view.call(
            {
              cmd: "GetAttachmentTransferMetadata",
              message_id: input.messageId,
              attachment_id: input.attachmentId,
            },
            downloadOptions,
          ),
          "AttachmentTransferMetadata",
        );
        const metadata = metaReply.metadata;
        if (
          metadata.message_id !== input.messageId ||
          metadata.attachment_id !== input.attachmentId ||
          !Number.isSafeInteger(metadata.length_bytes) ||
          metadata.length_bytes < 0 ||
          !Number.isSafeInteger(metadata.max_chunk_bytes) ||
          metadata.max_chunk_bytes < 1 ||
          metadata.max_chunk_bytes > MAX_ATTACHMENT_CHUNK_BYTES ||
          !/^[0-9a-f]{64}$/.test(metadata.sha256)
        ) {
          throw new MxrError("Daemon returned invalid attachment transfer metadata.", "invalid_attachment_metadata");
        }
        const bytes = new Uint8Array(metadata.length_bytes);
        let offset = 0;
        while (offset < metadata.length_bytes) {
          downloadOptions.signal?.throwIfAborted();
          const length = Math.min(metadata.max_chunk_bytes, metadata.length_bytes - offset);
          const chunkReply = expectReply(
            await view.call(
              {
                cmd: "ReadAttachmentChunk",
                message_id: input.messageId,
                attachment_id: input.attachmentId,
                offset,
                length,
              },
              downloadOptions,
            ),
            "AttachmentChunk",
          );
          const chunk = chunkReply.chunk;
          if (
            chunk.message_id !== input.messageId ||
            chunk.attachment_id !== input.attachmentId ||
            chunk.offset !== offset
          ) {
            throw new MxrError("Daemon returned a mismatched attachment chunk.", "invalid_attachment_chunk");
          }
          const decoded = decodeBase64Strict(chunk.data_base64, length);
          bytes.set(decoded, offset);
          offset += length;
          downloadOptions.onProgress?.({ receivedBytes: offset, totalBytes: metadata.length_bytes });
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
      },
      async uploadAttachment(input, uploadOptions = {}) {
        uploadOptions.signal?.throwIfAborted();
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
        const resourceId = input.resourceId ?? randomUUID();
        const sha256 = await sha256Hex(input.bytes);
        const metadata: Schemas["DraftAttachment"] = {
          id: resourceId,
          draft_id: input.draft.id,
          account_id: input.draft.account_id,
          filename: input.filename,
          mime_type: input.mimeType,
          content_id: input.contentId ?? null,
          content_location: input.contentLocation ?? null,
          length_bytes: input.bytes.byteLength,
          sha256,
        };
        expectReply(
          await view.call({ cmd: "BeginDraftAttachment", metadata }, uploadOptions),
          "DraftAttachment",
        );
        let offset = 0;
        while (offset < input.bytes.byteLength) {
          uploadOptions.signal?.throwIfAborted();
          const end = Math.min(offset + chunkSize, input.bytes.byteLength);
          expectReply(
            await view.call(
              {
                cmd: "WriteDraftAttachmentChunk",
                draft_id: input.draft.id,
                account_id: input.draft.account_id,
                resource_id: resourceId,
                offset,
                data_base64: encodeBase64Bytes(input.bytes.subarray(offset, end)),
              },
              uploadOptions,
            ),
            "Ack",
          );
          offset = end;
        }
        const finalized = expectReply(
          await view.call(
            {
              cmd: "FinalizeDraftAttachment",
              draft_id: input.draft.id,
              account_id: input.draft.account_id,
              resource_id: resourceId,
            },
            uploadOptions,
          ),
          "DraftAttachment",
        );
        return finalized.metadata;
      },
      async previewArchive(input, previewOptions = {}) {
        let workspace = input.workspace ?? previewOptions.workspace ?? view.workspace;
        if (!workspace) {
          const reply = expectReply(
            await view.call({ cmd: "GetArchiveWorkspace" }, previewOptions),
            "ArchiveWorkspace",
          );
          workspace = parseWorkspace(reply.workspace);
          if (!workspace) {
            throw new MxrError("Daemon did not return a valid archive workspace.", "invalid_workspace");
          }
          sessionWorkspace = workspace;
        }
        const identity: Schemas["ArchiveIdentityData"] = {
          workspace,
          caller_id: input.callerId ?? randomUUID(),
          operation_id: input.operationId ?? randomUUID(),
        };
        const reply = expectReply(
          await view.call(
            {
              cmd: "PreviewArchive",
              identity,
              mutation: { mutation: "Archive", message_ids: [...input.messageIds] },
            },
            { ...previewOptions, workspace },
          ),
          "ArchiveOperation",
        );
        return reply.operation;
      },
      async submitArchive(operation, submitOptions = {}) {
        const workspace = submitOptions.workspace ?? operation.identity.workspace;
        const reply = expectReply(
          await view.call(
            {
              cmd: "SubmitArchive",
              identity: operation.identity,
              review_id: operation.review_id,
              mutation: {
                mutation: "Archive",
                message_ids: operation.items.map((item) => item.message_id),
              },
            },
            { ...submitOptions, workspace },
          ),
          "ArchiveOperation",
        );
        return reply.operation;
      },
      async waitForArchive(identity, waitOptions = {}) {
        const pollIntervalMs = waitOptions.pollIntervalMs ?? DEFAULT_ARCHIVE_POLL_MS;
        const deadline =
          waitOptions.timeoutMs !== undefined && waitOptions.timeoutMs > 0
            ? Date.now() + waitOptions.timeoutMs
            : undefined;
        const workspace = waitOptions.workspace ?? identity.workspace;
        for (;;) {
          waitOptions.signal?.throwIfAborted();
          const remaining = deadline !== undefined ? deadline - Date.now() : undefined;
          if (remaining !== undefined && remaining <= 0) {
            throw new BridgeTimeoutError(waitOptions.timeoutMs ?? 0);
          }
          const reply = expectReply(
            await view.call(
              { cmd: "GetArchiveOperation", identity },
              {
                signal: waitOptions.signal,
                timeoutMs: remaining,
                workspace,
              },
            ),
            "ArchiveOperation",
          );
          waitOptions.onPoll?.(reply.operation);
          if (!reply.operation.running) return reply.operation;
          const after = deadline !== undefined ? deadline - Date.now() : undefined;
          if (after !== undefined && after <= 0) {
            throw new BridgeTimeoutError(waitOptions.timeoutMs ?? 0);
          }
          await sleepAbortable(
            after !== undefined ? Math.min(pollIntervalMs, after) : pollIntervalMs,
            waitOptions.signal,
          );
        }
      },
      async waitForJob(jobId, waitOptions = {}) {
        const pollIntervalMs = waitOptions.pollIntervalMs ?? DEFAULT_JOB_POLL_MS;
        const deadline =
          waitOptions.timeoutMs !== undefined && waitOptions.timeoutMs > 0
            ? Date.now() + waitOptions.timeoutMs
            : undefined;
        for (;;) {
          waitOptions.signal?.throwIfAborted();
          const remaining = deadline !== undefined ? deadline - Date.now() : undefined;
          if (remaining !== undefined && remaining <= 0) {
            throw new BridgeTimeoutError(waitOptions.timeoutMs ?? 0);
          }
          const reply = expectReply(
            await view.call(
              { cmd: "GetJob", job_id: jobId },
              {
                signal: waitOptions.signal,
                timeoutMs: remaining,
                workspace: waitOptions.workspace,
              },
            ),
            "Job",
          );
          waitOptions.onPoll?.(reply.job);
          if (reply.job.status !== "queued" && reply.job.status !== "running") {
            return reply.job;
          }
          const after = deadline !== undefined ? deadline - Date.now() : undefined;
          if (after !== undefined && after <= 0) {
            throw new BridgeTimeoutError(waitOptions.timeoutMs ?? 0);
          }
          await sleepAbortable(
            after !== undefined ? Math.min(pollIntervalMs, after) : pollIntervalMs,
            waitOptions.signal,
          );
        }
      },
      async close() {
        if (closed) return;
        closed = true;
        closeController.abort();
        link?.close();
        link = undefined;
        for (const sub of [...subscribers]) {
          sub.closed = true;
          subscribers.delete(sub);
          sub.onStatus?.({ state: "closed" });
          sub.resolveDone();
        }
      },
    };
    return view;
  };

  return makeView(options.workspace);
}
