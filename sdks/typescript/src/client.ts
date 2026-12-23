import type { components, paths } from "./generated.js";
import {
  BridgeNetworkError,
  BridgeRequestError,
  BridgeTimeoutError,
  BridgeUnauthorizedError,
  MxrError,
  WorkspaceConflictError,
  isAbortError,
  parseBridgeError,
} from "./errors.js";
import type { DaemonEvent, DaemonEventHandler } from "./events.js";
import { DEFAULT_BRIDGE_URL, fetchLocalToken, type BridgeCredentials } from "./localToken.js";
import { PROTOCOL_VERSION } from "./protocol.js";
import {
  streamBridgeEvents,
  subscribeBridgeEvents,
  type EventStreamStatus,
  type EventSubscription,
} from "./sse.js";
import {
  parseWorkspace,
  parseWorkspaceHeader,
  sameWorkspaceOwner,
  type WorkspaceOwner,
  type WorkspaceTracker,
} from "./workspace.js";
import {
  checkBridgeProtocol,
  downloadAttachment,
  previewArchive,
  submitArchive,
  uploadAttachment,
  waitForArchive,
  waitForJob,
  type DownloadAttachmentInput,
  type DownloadAttachmentOptions,
  type DownloadedAttachmentData,
  type PreviewArchiveInput,
  type UploadAttachmentInput,
  type UploadAttachmentOptions,
  type UploadedAttachmentData,
  type WaitWorkflowOptions,
  type WorkflowCallOptions,
} from "./workflows.js";

/** All generated OpenAPI component schemas exposed by the mxr HTTP bridge. */
export type Schemas = components["schemas"];
/** Full tagged union of daemon IPC reply payloads (`{ kind: "..." }`). */
export type ResponseData = Schemas["ResponseData"];
/** Extracts a specific {@link ResponseData} variant by its `kind` tag. */
export type Reply<K extends ResponseData["kind"]> = Extract<ResponseData, { kind: K }>;

/** Validates a {@link ResponseData} payload at runtime and narrows it to the requested `kind` variant. */
export function expectReply<K extends ResponseData["kind"]>(
  response: ResponseData,
  kind: K,
): Reply<K> {
  if (response && typeof response === "object" && response.kind === kind) {
    return response as Reply<K>;
  }
  const actual =
    response && typeof response === "object" && "kind" in response
      ? String((response as { kind: unknown }).kind)
      : typeof response;
  throw new MxrError(
    `Expected bridge reply kind "${kind}", received "${actual}".`,
    "unexpected_reply",
  );
}

/** HTTP methods supported by {@link MxrClient.request} and {@link MxrClient.requestRaw}. */
export type HttpMethod = "get" | "post" | "put" | "patch" | "delete" | "head";
/** Response body decoding mode for bridge requests. */
export type ParseAs = "json" | "text" | "blob" | "arrayBuffer" | "bytes" | "response";

type Prettify<T> = { [K in keyof T]: T[K] } & {};
type IsUnion<T, U = T> = T extends unknown ? ([U] extends [T] ? false : true) : never;

type SuccessContent<Op> = Op extends { responses: { 200: { content: infer C } } } ? C : never;

type AllowedParseAs<Op> = "application/json" extends keyof SuccessContent<Op>
  ? ParseAs
  : "application/octet-stream" extends keyof SuccessContent<Op>
    ? "bytes" | "blob" | "arrayBuffer" | "response"
    : "text/html" extends keyof SuccessContent<Op>
      ? "text" | "response"
      : "text/event-stream" extends keyof SuccessContent<Op>
        ? "text" | "response"
        : ParseAs;

type DefaultParseAs<Op> = "application/json" extends keyof SuccessContent<Op>
  ? "json"
  : "application/octet-stream" extends keyof SuccessContent<Op>
    ? "bytes" | "blob" | "arrayBuffer" | "response"
    : "text/html" extends keyof SuccessContent<Op>
      ? "text" | "response"
      : "text/event-stream" extends keyof SuccessContent<Op>
        ? "text" | "response"
        : "json";

type RequiredKeys<T> = {
  [K in keyof T]-?: Record<string, never> extends Pick<T, K> ? never : K;
}[keyof T];

type HasRequiredKey<T> = [RequiredKeys<T>] extends [never] ? false : true;

type PathsWithMethod<M extends Exclude<HttpMethod, "head">> = {
  [P in keyof paths]: [NonNullable<paths[P][M]>] extends [never] ? never : P;
}[keyof paths];

type Operation<P extends keyof paths, M extends Exclude<HttpMethod, "head">> = NonNullable<
  paths[P][M]
>;

type PathParams<Op> = Op extends { parameters: { path: infer P } }
  ? [NonNullable<P>] extends [never]
    ? never
    : NonNullable<P>
  : never;

type QueryParams<Op> = Op extends { parameters: { query?: infer Q } }
  ? [NonNullable<Q>] extends [never]
    ? never
    : NonNullable<Q>
  : never;

type IsQueryRequired<Op> = Op extends { parameters: { query: infer Q } }
  ? [NonNullable<Q>] extends [never]
    ? false
    : HasRequiredKey<NonNullable<Q>>
  : false;

type BodyContent<RB> = RB extends { content: infer C }
  ? C extends { "application/json": infer Json }
    ? Json
    : C extends { "application/x-www-form-urlencoded": infer Form }
      ? Form | URLSearchParams | string
      : C extends { "multipart/form-data": infer Multi }
        ? Multi | FormData
        : C[keyof C]
  : never;

type RequestBody<Op> = Op extends { requestBody: infer RB }
  ? [NonNullable<RB>] extends [never]
    ? never
    : BodyContent<NonNullable<RB>>
  : Op extends { requestBody?: infer RB }
    ? [NonNullable<RB>] extends [never]
      ? never
      : BodyContent<NonNullable<RB>>
    : never;

type IsBodyRequired<Op> = Op extends { requestBody: infer RB }
  ? [NonNullable<RB>] extends [never]
    ? false
    : undefined extends RB
      ? false
      : true
  : false;

type RequiresWorkspace<Op> = Op extends {
  parameters: { header: { "X-Mxr-Workspace": string } };
}
  ? true
  : false;

type OwnerPath<M extends Exclude<HttpMethod, "head">> = {
  [P in PathsWithMethod<M>]: RequiresWorkspace<Operation<P, M>> extends true ? P : never;
}[PathsWithMethod<M>];

const OWNER_OPERATIONS: {
  readonly [M in Exclude<HttpMethod, "head">]: Readonly<Record<OwnerPath<M>, true>>;
} = {
  get: {
    "/api/v1/mail/drafts": true,
    "/api/v1/mail/drafts/sync-status": true,
    "/api/v1/mail/drafts/{draft_id}/sync-status": true,
    "/api/v1/mail/send-outcomes/{operation_id}": true,
  },
  post: {
    "/api/v1/mail/compose/session": true,
    "/api/v1/mail/compose/session/attachment": true,
    "/api/v1/mail/compose/session/audience": true,
    "/api/v1/mail/compose/session/collaborators": true,
    "/api/v1/mail/compose/session/discard": true,
    "/api/v1/mail/compose/session/promises": true,
    "/api/v1/mail/compose/session/refresh": true,
    "/api/v1/mail/compose/session/restore": true,
    "/api/v1/mail/compose/session/safety-check": true,
    "/api/v1/mail/compose/session/save": true,
    "/api/v1/mail/compose/session/schedule": true,
    "/api/v1/mail/compose/session/send": true,
    "/api/v1/mail/compose/session/update": true,
    "/api/v1/mail/drafts/save-local": true,
    "/api/v1/mail/drafts/{draft_id}/reset-orphan": true,
    "/api/v1/mail/drafts/{draft_id}/resolve-conflict": true,
    "/api/v1/mail/drafts/{draft_id}/retry-sync": true,
    "/api/v1/mail/drafts/{draft_id}/send-stored": true,
    "/api/v1/mail/recovery/activate": true,
    "/api/v1/mail/recovery/prepare-draft": true,
    "/api/v1/mail/scheduled-sends": true,
    "/api/v1/mail/send-outcomes/{operation_id}/recover": true,
  },
  put: {},
  patch: {},
  delete: {
    "/api/v1/mail/drafts/{draft_id}/stored": true,
    "/api/v1/mail/scheduled-sends/{draft_id}": true,
  },
};

const WORKSPACE_PATH = "/api/v1/mail/archive-operations/workspace";

function needsWorkspace(method: HttpMethod, path: string): boolean {
  return method !== "head" && Object.hasOwn(OWNER_OPERATIONS[method], path);
}

type SuccessStatus = 200 | 201 | 202 | 203 | 204 | 205 | 206 | "2XX";

type ExtractContent<R> = R extends { content: infer C }
  ? [NonNullable<C>] extends [never]
    ? void
    : C extends { "application/json": infer Data }
      ? Data
      : C extends { "*/*": infer Data }
        ? Data
        : C extends { "text/plain": infer Data }
          ? Data
          : C[keyof C]
  : void;

type SuccessResponse<Op> = Op extends { responses: infer Responses }
  ? Extract<keyof Responses, SuccessStatus> extends never
    ? unknown
    : {
        [S in Extract<keyof Responses, SuccessStatus>]: S extends 204 | 205
          ? void
          : ExtractContent<Responses[S]>;
      }[Extract<keyof Responses, SuccessStatus>]
  : unknown;

export type ParsedResponse<Op, R extends ParseAs = "json"> = R extends "response"
  ? Response
  : R extends "blob"
    ? Blob
    : R extends "arrayBuffer"
      ? ArrayBuffer
      : R extends "bytes"
        ? Uint8Array
        : R extends "text"
          ? string
          : SuccessResponse<Op>;

/** Retry backoff settings. By default only `GET` and `HEAD` retry automatically. */
export interface RetryOptions {
  maxRetries?: number | undefined;
  initialDelayMs?: number | undefined;
  maxDelayMs?: number | undefined;
  jitterRatio?: number | undefined;
}

/** Context passed to a dynamic {@link TokenProvider} callback. */
export interface TokenProviderContext {
  /** True when the client is recovering from an HTTP 401 response. */
  forceRefresh: boolean;
  /** Token string that was rejected with 401, if any. */
  rejectedToken?: string | undefined;
}

/** Static bearer token string or async callback returning the active bridge token. */
export type TokenProvider =
  | string
  | ((context: TokenProviderContext) => string | undefined | Promise<string | undefined>);

/** Shared per-request options for all {@link MxrClient} calls. */
export interface BaseCallOptions<R extends ParseAs = "json"> {
  headers?: HeadersInit | undefined;
  /** Caller cancellation signal. Aborting rejects with `AbortError` (`isAbortError`). */
  signal?: AbortSignal | undefined;
  /** Per-attempt timeout in milliseconds, covering the response body. Expiring rejects with {@link BridgeTimeoutError}. */
  timeoutMs?: number | undefined;
  /** Absolute epoch timestamp (ms) deadline across retries. Expiring rejects with {@link BridgeTimeoutError}. */
  expiresAt?: number | undefined;
  /**
   * Epoch timestamp (ms) after which the request is not sent, such as the end of an undo window. Unlike
   * `expiresAt`, a request that was already sent runs to completion. Rejects with {@link BridgeTimeoutError}.
   */
  sendBefore?: number | undefined;
  /** Override default retry policy. Pass `true` or {@link RetryOptions} to opt a mutation into retries. */
  retry?: boolean | RetryOptions | undefined;
  /** Override the `X-Mxr-Workspace` owner sent on this request. */
  workspace?: WorkspaceOwner | undefined;
  /** Override how the response body is decoded (`"json"`, `"bytes"`, `"blob"`, `"arrayBuffer"`, `"text"`, or `"response"`). */
  parseAs?: R | undefined;
}

type ParamsObject<PathP, QueryP, QueryReq extends boolean> = Prettify<
  ([PathP] extends [never] ? Record<never, never> : { path: PathP }) &
    ([QueryP] extends [never]
      ? Record<never, never>
      : QueryReq extends true
        ? { query: QueryP }
        : { query?: QueryP | undefined })
>;

type ParamsField<Op> = [PathParams<Op>] extends [never]
  ? [QueryParams<Op>] extends [never]
    ? { params?: never }
    : IsQueryRequired<Op> extends true
      ? { params: ParamsObject<never, QueryParams<Op>, true> }
      : { params?: ParamsObject<never, QueryParams<Op>, false> | undefined }
  : { params: ParamsObject<PathParams<Op>, QueryParams<Op>, IsQueryRequired<Op>> };

type BodyField<Op> = [RequestBody<Op>] extends [never]
  ? { body?: never }
  : IsBodyRequired<Op> extends true
    ? { body: RequestBody<Op> }
    : { body?: RequestBody<Op> | undefined };

type ParseAsField<DefaultR extends ParseAs, R extends ParseAs> = "json" extends DefaultR
  ? { parseAs?: R | undefined }
  : { parseAs: R };

type WorkspaceField<Op, Bound extends boolean> = [RequiresWorkspace<Op>, Bound] extends [
  true,
  false,
]
  ? { workspace: WorkspaceOwner }
  : { workspace?: WorkspaceOwner | undefined };

type CleanRequestOptions<
  R extends ParseAs,
  DefaultR extends ParseAs,
  WorkspaceF,
  ParamsF,
  BodyF,
> = Omit<BaseCallOptions<R>, "parseAs" | "workspace"> &
  ParseAsField<DefaultR, R> &
  WorkspaceF &
  ParamsF &
  BodyF;

/** Options for one typed call. `workspace` is required when the route needs it and the client is not `Bound`. */
export type OperationRequestOptions<
  Op,
  R extends ParseAs = DefaultParseAs<Op>,
  Bound extends boolean = false,
> = CleanRequestOptions<
  R,
  DefaultParseAs<Op>,
  WorkspaceField<Op, Bound>,
  ParamsField<Op>,
  BodyField<Op>
>;

type MaybeOptionalArgs<P, Op, R extends ParseAs, Bound extends boolean> =
  IsUnion<P> extends true
    ? [options?: OperationRequestOptions<Op, R, Bound>]
    : HasRequiredKey<OperationRequestOptions<Op, R, Bound>> extends true
      ? [options: OperationRequestOptions<Op, R, Bound>]
      : [options?: OperationRequestOptions<Op, R, Bound>];

export interface UntypedRequestOptions<R extends ParseAs = "json"> extends BaseCallOptions<R> {
  params?: {
    path?: Record<string, string | number>;
    query?: Record<string, unknown>;
  };
  body?: unknown;
}

export interface RequestHookContext {
  method: string;
  path: string;
  url: string;
  headers: Headers;
  attempt: number;
}

export interface ResponseHookContext {
  method: string;
  path: string;
  url: string;
  response: Response;
  attempt: number;
  durationMs: number;
}

export interface ErrorHookContext {
  method: string;
  path: string;
  url: string;
  error: Error;
  attempt: number;
  willRetry: boolean;
}

/** Lifecycle hooks invoked around every bridge HTTP attempt. */
export interface MxrClientHooks {
  onRequest?: (context: RequestHookContext) => void | Promise<void>;
  onResponse?: (context: ResponseHookContext) => void | Promise<void>;
  onError?: (context: ErrorHookContext) => void | Promise<void>;
}

/** Configuration options for {@link createMxrClient}. */
export interface MxrClientOptions {
  /** Base HTTP(S) URL of the mxr bridge (defaults to `http://127.0.0.1:42829`). */
  baseUrl?: string | undefined;
  /** Static bearer token or dynamic async token provider. */
  token?: TokenProvider | undefined;
  /** When true (default), falls back to `/api/v1/auth/local-token` if no token is provided or on 401. */
  autoLocalToken?: boolean | undefined;
  /**
   * Expected daemon workspace owner sent in `X-Mxr-Workspace`. Pass a {@link WorkspaceTracker} to follow the
   * mailbox that the bridge serves.
   */
  workspace?: WorkspaceOwner | (() => WorkspaceOwner | undefined) | WorkspaceTracker | undefined;
  /**
   * Sends `X-Mxr-Workspace` on mutations and on the reads that need it (`"mutations"`, default), or on every
   * request and event stream (`"all"`).
   */
  workspaceMode?: "mutations" | "all" | undefined;
  /** When true, throws {@link WorkspaceConflictError} if the bridge echoes a different workspace owner. */
  enforceWorkspace?: boolean | undefined;
  /** Called whenever a bridge response or SSE stream reports an `X-Mxr-Workspace` header. */
  onWorkspace?: ((workspace: WorkspaceOwner) => void) | undefined;
  /** Default per-attempt timeout in milliseconds (defaults to `30000`). */
  timeoutMs?: number | undefined;
  /** Default retry configuration for safe `GET` and `HEAD` requests. */
  retry?: RetryOptions | undefined;
  /** Runs before every request and event-stream connection. A rejection ends the call or stream with that error. */
  guard?: (() => void | Promise<void>) | undefined;
  /** Replaces the error that a failed call rejects with. Not called when the caller aborts. */
  mapError?: ((error: Error) => Error) | undefined;
  /** Request, response, and error observability hooks. */
  hooks?: MxrClientHooks | undefined;
  /** Custom Fetch API implementation (defaults to `globalThis.fetch`). */
  fetch?: typeof globalThis.fetch | undefined;
  /** WebSocket used when a daemon does not serve the event stream (defaults to `globalThis.WebSocket`). */
  WebSocket?: typeof globalThis.WebSocket | undefined;
  /** Fetch credentials mode (`"omit"`, `"same-origin"`, or `"include"`). */
  credentials?: BridgeCredentials | undefined;
  /** Random number generator override for retry and reconnect jitter. */
  random?: (() => number) | undefined;
}

/** Options for {@link MxrClient.subscribeEvents}. */
export interface SubscribeOptions {
  onEvent: DaemonEventHandler;
  onError?: ((error: Error) => void) | undefined;
  onConnected?: (() => void) | undefined;
  onHeartbeat?: (() => void) | undefined;
  onReset?: ((reset: { cursor?: string; reason?: string }) => void) | undefined;
  /** Called when the stream connects, drops, retries or ends. */
  onStatus?: ((status: EventStreamStatus) => void) | undefined;
  /** Called when the replay cursor moves. Store it and pass it back as `lastEventId` to resume. */
  onCursor?: ((cursor: string | undefined) => void) | undefined;
  signal?: AbortSignal | undefined;
  lastEventId?: string | undefined;
  minBackoffMs?: number | undefined;
  maxBackoffMs?: number | undefined;
  stableConnectionMs?: number | undefined;
  idleTimeoutMs?: number | undefined;
  jitterRatio?: number | undefined;
}

/** Options for {@link MxrClient.events}. */
export type StreamOptions = Omit<SubscribeOptions, "onEvent">;

/**
 * Typed HTTP and SSE client for the mxr local HTTP bridge.
 * `Bound` is true when the client was created with a `workspace`, so calls that need one may leave it out.
 */
export interface MxrClient<Bound extends boolean = false> {
  readonly baseUrl: string;
  /** True when the client was created with a `workspace`. */
  readonly workspaceBound: Bound extends true ? true : boolean;
  /** Sends a typed `GET` request to an OpenAPI bridge path. */
  get<
    P extends PathsWithMethod<"get">,
    R extends AllowedParseAs<Operation<P, "get">> = DefaultParseAs<Operation<P, "get">>,
  >(
    path: P,
    ...args: MaybeOptionalArgs<P, Operation<P, "get">, R, Bound>
  ): Promise<ParsedResponse<Operation<P, "get">, R>>;
  /** Sends a typed `POST` request to an OpenAPI bridge path. Never auto-retries unless `retry` is set. */
  post<
    P extends PathsWithMethod<"post">,
    R extends AllowedParseAs<Operation<P, "post">> = DefaultParseAs<Operation<P, "post">>,
  >(
    path: P,
    ...args: MaybeOptionalArgs<P, Operation<P, "post">, R, Bound>
  ): Promise<ParsedResponse<Operation<P, "post">, R>>;
  /** Sends a typed `PUT` request to an OpenAPI bridge path. Never auto-retries unless `retry` is set. */
  put<
    P extends PathsWithMethod<"put">,
    R extends AllowedParseAs<Operation<P, "put">> = DefaultParseAs<Operation<P, "put">>,
  >(
    path: P,
    ...args: MaybeOptionalArgs<P, Operation<P, "put">, R, Bound>
  ): Promise<ParsedResponse<Operation<P, "put">, R>>;
  /** Sends a typed `PATCH` request to an OpenAPI bridge path. Never auto-retries unless `retry` is set. */
  patch<
    P extends PathsWithMethod<"patch">,
    R extends AllowedParseAs<Operation<P, "patch">> = DefaultParseAs<Operation<P, "patch">>,
  >(
    path: P,
    ...args: MaybeOptionalArgs<P, Operation<P, "patch">, R, Bound>
  ): Promise<ParsedResponse<Operation<P, "patch">, R>>;
  /** Sends a typed `DELETE` request to an OpenAPI bridge path. Never auto-retries unless `retry` is set. */
  del<
    P extends PathsWithMethod<"delete">,
    R extends AllowedParseAs<Operation<P, "delete">> = DefaultParseAs<Operation<P, "delete">>,
  >(
    path: P,
    ...args: MaybeOptionalArgs<P, Operation<P, "delete">, R, Bound>
  ): Promise<ParsedResponse<Operation<P, "delete">, R>>;
  /** Escape hatch for untyped requests against custom or undocumented routes. Decodes JSON unless `parseAs` is set. */
  request<T = unknown>(
    method: HttpMethod,
    path: string,
    options?: UntypedRequestOptions<ParseAs>,
  ): Promise<T>;
  /** Returns the raw Fetch `Response` without throwing on `304 Not Modified` or parsing JSON. */
  requestRaw(
    method: HttpMethod,
    path: string,
    options?: Omit<UntypedRequestOptions<"response">, "parseAs">,
  ): Promise<Response>;
  /** Returns a 2-tuple prefix cache key `["mxr", path]` for TanStack Query prefix invalidation. */
  queryKey<P extends PathsWithMethod<"get">>(path: P): readonly ["mxr", P];
  /** Returns an exact 3-tuple cache key `["mxr", path, params]` for TanStack Query. */
  queryKey<
    P extends PathsWithMethod<"get">,
    Params extends NonNullable<ParamsField<Operation<P, "get">>["params"]>,
  >(
    path: P,
    params: Params,
  ): readonly ["mxr", P, Params];
  /** Subscribes to live daemon SSE events using callbacks with automatic reconnect and cursor replay. */
  subscribeEvents(options: SubscribeOptions): EventSubscription;
  /** Streams live daemon SSE events as an `AsyncIterable`. Breaking out of `for await` closes the stream. */
  events(options?: StreamOptions): AsyncIterable<DaemonEvent>;
  /** Queries `/api/v1/health` and validates protocol compatibility, throwing {@link ProtocolMismatchError} if incompatible. */
  checkProtocol(
    options?: Pick<WorkflowCallOptions, "signal" | "timeoutMs">,
  ): Promise<Schemas["HealthResponse"]>;
  /** Downloads an attachment in bounded chunks and verifies its byte length and SHA-256 digest. */
  downloadAttachment(
    input: DownloadAttachmentInput,
    options?: DownloadAttachmentOptions,
  ): Promise<DownloadedAttachmentData>;
  /** Uploads attachment bytes to an active compose session in bounded chunks and finalizes the draft revision. */
  uploadAttachment(
    input: UploadAttachmentInput,
    options?: UploadAttachmentOptions,
  ): Promise<UploadedAttachmentData>;
  /** Plans a recoverable archive operation without executing it. */
  previewArchive(
    input: PreviewArchiveInput,
    options?: WorkflowCallOptions,
  ): Promise<Schemas["ArchiveOperationData"]>;
  /** Submits a previewed archive operation. */
  submitArchive(
    operation: Schemas["ArchiveOperationData"],
    options?: WorkflowCallOptions,
  ): Promise<Schemas["ArchiveOperationData"]>;
  /** Polls a submitted archive operation until it finishes running. */
  waitForArchive(
    identity: Schemas["ArchiveIdentityData"],
    options?: WaitWorkflowOptions<Schemas["ArchiveOperationData"]>,
  ): Promise<Schemas["ArchiveOperationData"]>;
  /** Polls a background daemon job until its status is no longer `"queued"` or `"running"`. */
  waitForJob(
    jobId: string,
    options?: WaitWorkflowOptions<Schemas["JobData"]>,
  ): Promise<Schemas["JobData"]>;
}

const DEFAULT_TIMEOUT_MS = 30_000;
const DEFAULT_RETRY: Required<RetryOptions> = {
  maxRetries: 2,
  initialDelayMs: 250,
  maxDelayMs: 5_000,
  jitterRatio: 0.25,
};
const RETRYABLE_STATUSES = new Set([408, 429, 500, 502, 503, 504]);

interface Exchange {
  response: Response;
  read<T>(consume: () => Promise<T>): Promise<T>;
  release(): void;
}

function validateBaseUrl(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) {
    throw new MxrError("baseUrl must be a non-empty http(s) URL.", "invalid_base_url");
  }
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch (error) {
    throw new MxrError(`Invalid baseUrl: ${trimmed}`, "invalid_base_url", { cause: error });
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    throw new MxrError(
      `baseUrl must use http: or https:, got ${parsed.protocol}`,
      "invalid_base_url",
    );
  }
  if (parsed.username || parsed.password) {
    throw new MxrError("baseUrl must not embed credentials.", "invalid_base_url");
  }
  if (parsed.search || parsed.hash) {
    throw new MxrError("baseUrl must not include query or hash fragments.", "invalid_base_url");
  }
  return parsed.href.replace(/\/+$/, "");
}

function interpolatePath(
  template: string,
  pathParams?: Record<string, unknown>,
  queryParams?: Record<string, unknown>,
): string {
  let resolved = template;
  if (pathParams) {
    for (const [key, value] of Object.entries(pathParams)) {
      if (value === undefined || value === null || String(value).length === 0) {
        throw new MxrError(`Missing required path parameter "${key}".`, "missing_path_param");
      }
      resolved = resolved.replaceAll(`{${key}}`, encodeURIComponent(String(value)));
    }
  }
  const missingMatch = /\{([^}]+)\}/.exec(resolved);
  if (missingMatch) {
    throw new MxrError(
      `Missing required path parameter "${missingMatch[1]}".`,
      "missing_path_param",
    );
  }
  if (queryParams) {
    const search = new URLSearchParams();
    for (const [key, value] of Object.entries(queryParams)) {
      if (value === undefined || value === null) continue;
      if (Array.isArray(value)) {
        for (const item of value) {
          if (item === undefined || item === null) continue;
          search.append(key, String(item));
        }
      } else {
        search.set(key, String(value));
      }
    }
    const qs = search.toString();
    if (qs) resolved += `?${qs}`;
  }
  return resolved;
}

function isRawBodyInit(value: unknown): value is BodyInit {
  if (typeof value === "string") return true;
  if (value instanceof URLSearchParams) return true;
  if (typeof Blob !== "undefined" && value instanceof Blob) return true;
  if (typeof FormData !== "undefined" && value instanceof FormData) return true;
  if (value instanceof ArrayBuffer || ArrayBuffer.isView(value)) return true;
  if (typeof ReadableStream !== "undefined" && value instanceof ReadableStream) return true;
  return false;
}

function awaitWithSignal<T>(promise: Promise<T>, signal?: AbortSignal): Promise<T> {
  if (!signal) return promise;
  signal.throwIfAborted();
  return new Promise<T>((resolve, reject) => {
    const onAbort = () =>
      reject(signal.reason ?? new DOMException("The operation was aborted.", "AbortError"));
    signal.addEventListener("abort", onAbort, { once: true });
    promise.then(
      (value) => {
        signal.removeEventListener("abort", onAbort);
        resolve(value);
      },
      (error) => {
        signal.removeEventListener("abort", onAbort);
        reject(error);
      },
    );
  });
}

function sleepAbortable(ms: number, signal?: AbortSignal): Promise<void> {
  if (ms <= 0) return Promise.resolve();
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

function isJsonContentType(contentType: string): boolean {
  const mime = contentType.split(";")[0]?.trim().toLowerCase() ?? "";
  return mime === "application/json" || mime.endsWith("+json");
}

function isRetryableError(error: unknown): boolean {
  if (error instanceof BridgeNetworkError || error instanceof BridgeTimeoutError) {
    return true;
  }
  if (error instanceof BridgeRequestError) {
    if (error.headers?.get("x-mxr-offline") === "1") return false;
    return RETRYABLE_STATUSES.has(error.status);
  }
  return false;
}

function resolveRetryConfig(
  method: HttpMethod,
  clientRetry: RetryOptions | undefined,
  callRetry: boolean | RetryOptions | undefined,
): Required<RetryOptions> {
  const safeMethod = method === "get" || method === "head";
  if (callRetry === false) {
    return { ...DEFAULT_RETRY, ...clientRetry, maxRetries: 0 };
  }
  if (callRetry === undefined && !safeMethod) {
    return { ...DEFAULT_RETRY, ...clientRetry, maxRetries: 0 };
  }
  const perCall = typeof callRetry === "object" ? callRetry : undefined;
  return {
    ...DEFAULT_RETRY,
    ...clientRetry,
    ...perCall,
  };
}

/** A client configuration that always has a workspace. */
export interface BoundWorkspaceOption {
  workspace: WorkspaceOwner | (() => WorkspaceOwner) | WorkspaceTracker;
}

/** Creates a runtime-agnostic typed client for the mxr local HTTP bridge. */
export function createMxrClient(options: MxrClientOptions & BoundWorkspaceOption): MxrClient<true>;
export function createMxrClient(options?: MxrClientOptions): MxrClient;
export function createMxrClient(options: MxrClientOptions = {}): MxrClient {
  const baseUrl = validateBaseUrl(options.baseUrl ?? DEFAULT_BRIDGE_URL);
  const fetchImpl: typeof globalThis.fetch =
    options.fetch ?? ((input, init) => globalThis.fetch(input, init));
  const autoLocalToken = options.autoLocalToken ?? true;
  const defaultTimeoutMs = options.timeoutMs ?? DEFAULT_TIMEOUT_MS;
  const workspaceMode = options.workspaceMode ?? "mutations";
  const enforceWorkspace = options.enforceWorkspace ?? false;
  const random = options.random ?? Math.random;

  const tracker =
    typeof options.workspace === "object" && "observe" in options.workspace
      ? options.workspace
      : undefined;

  let cachedLocalToken: string | undefined;
  let installedToken: string | undefined;
  let installedGeneration = 0;
  let resolutionGeneration = 0;
  let inflightWorkspace: Promise<void> | undefined;
  let inflightInitialToken: Promise<string | undefined> | undefined;
  let inflightRefreshToken: Promise<string | undefined> | undefined;

  function adoptToken(token: string, generation: number): string {
    if (generation >= installedGeneration) {
      installedToken = token;
      installedGeneration = generation;
    }
    return token;
  }

  function clearRejectedInstall(rejectedToken: string | undefined, generation: number): void {
    if (
      rejectedToken !== undefined &&
      installedToken === rejectedToken &&
      installedGeneration <= generation
    ) {
      installedToken = undefined;
    }
  }

  async function resolveTokenInternal(
    forceRefresh: boolean,
    rejectedToken?: string,
  ): Promise<string | undefined> {
    const generation = ++resolutionGeneration;
    if (typeof options.token === "function") {
      const provided = await options.token({ forceRefresh, rejectedToken });
      if (provided) return adoptToken(provided, generation);
      if (!autoLocalToken) {
        if (forceRefresh) clearRejectedInstall(rejectedToken, generation);
        return undefined;
      }
    } else if (typeof options.token === "string" && options.token.length > 0) {
      return adoptToken(options.token, generation);
    }

    if (!autoLocalToken) return undefined;
    if (!forceRefresh && cachedLocalToken && cachedLocalToken !== rejectedToken) {
      return adoptToken(cachedLocalToken, generation);
    }

    const fetchTimeout = defaultTimeoutMs > 0 ? Math.min(defaultTimeoutMs, 10_000) : undefined;
    const fetched = await fetchLocalToken(baseUrl, {
      fetch: fetchImpl,
      credentials: options.credentials,
      timeoutMs: fetchTimeout,
    });
    if (fetched) {
      if (generation >= installedGeneration) cachedLocalToken = fetched;
      adoptToken(fetched, generation);
    } else if (forceRefresh && generation >= installedGeneration) {
      cachedLocalToken = undefined;
      clearRejectedInstall(rejectedToken, generation);
    }
    return fetched;
  }

  async function resolveToken(context?: {
    forceRefresh?: boolean;
    rejectedToken?: string;
    signal?: AbortSignal;
  }): Promise<string | undefined> {
    const forceRefresh = context?.forceRefresh ?? false;
    const rejectedToken = context?.rejectedToken;
    context?.signal?.throwIfAborted();

    if (forceRefresh) {
      if (inflightRefreshToken) {
        return await awaitWithSignal(inflightRefreshToken, context?.signal);
      }
      if (
        rejectedToken !== undefined &&
        installedToken !== undefined &&
        installedToken !== rejectedToken
      ) {
        return installedToken;
      }
      if (!inflightRefreshToken) {
        const pending = resolveTokenInternal(true, rejectedToken).finally(() => {
          if (inflightRefreshToken === pending) inflightRefreshToken = undefined;
        });
        inflightRefreshToken = pending;
      }
      return await awaitWithSignal(inflightRefreshToken, context?.signal);
    }

    if (typeof options.token === "string" && options.token.length > 0) {
      return options.token;
    }
    if (
      typeof options.token !== "function" &&
      cachedLocalToken &&
      cachedLocalToken !== rejectedToken
    ) {
      return cachedLocalToken;
    }

    if (!inflightInitialToken) {
      const pending = resolveTokenInternal(false, rejectedToken).finally(() => {
        if (inflightInitialToken === pending) inflightInitialToken = undefined;
      });
      inflightInitialToken = pending;
    }
    return await awaitWithSignal(inflightInitialToken, context?.signal);
  }

  function resolveWorkspace(override?: WorkspaceOwner): WorkspaceOwner | undefined {
    if (override) return override;
    if (typeof options.workspace === "function") return options.workspace();
    if (options.workspace && "observe" in options.workspace) return options.workspace.current();
    return options.workspace;
  }

  function reportWorkspace(workspace: WorkspaceOwner): void {
    tracker?.observe(workspace);
    options.onWorkspace?.(workspace);
  }

  async function discoverWorkspace(signal: AbortSignal | undefined): Promise<void> {
    inflightWorkspace ??= attemptCall("get", WORKSPACE_PATH)
      .then((reply) => {
        const workspace = parseWorkspace((reply as { workspace?: unknown } | undefined)?.workspace);
        if (!workspace) {
          throw new MxrError("Bridge did not say which mailbox it serves.", "workspace_unknown");
        }
        tracker?.observe(workspace);
      })
      .finally(() => {
        inflightWorkspace = undefined;
      });
    await awaitWithSignal(inflightWorkspace, signal);
  }

  function observeAndCheckWorkspace(
    response: Response,
    expected?: WorkspaceOwner,
  ): WorkspaceOwner | undefined {
    const parsed = parseWorkspaceHeader(response.headers.get("x-mxr-workspace"));
    if (!parsed.ok) {
      throw new MxrError(
        "Bridge returned an invalid x-mxr-workspace header.",
        "invalid_workspace_header",
      );
    }
    if (parsed.workspace) {
      if (enforceWorkspace && expected && !sameWorkspaceOwner(expected, parsed.workspace)) {
        throw new WorkspaceConflictError(
          "Bridge response workspace did not match the bound workspace.",
          expected,
          parsed.workspace,
        );
      }
      reportWorkspace(parsed.workspace);
    }
    return parsed.workspace;
  }

  async function executeAttempt(
    method: HttpMethod,
    path: string,
    url: string,
    reqOptions: UntypedRequestOptions<ParseAs> | undefined,
    attempt: number,
  ): Promise<unknown> {
    const userSignal = reqOptions?.signal;
    userSignal?.throwIfAborted();

    const expiresAt = reqOptions?.expiresAt;
    const sendBefore = reqOptions?.sendBefore;
    const checkDeadline = () => {
      if (sendBefore !== undefined && Date.now() >= sendBefore) {
        throw new BridgeTimeoutError(0, "The time to send this request has passed.");
      }
      if (expiresAt !== undefined && Date.now() >= expiresAt) {
        throw new BridgeTimeoutError(0, "Request deadline expired before completion.");
      }
    };
    checkDeadline();

    const configuredTimeout = reqOptions?.timeoutMs ?? defaultTimeoutMs;
    const remainingBudget =
      expiresAt !== undefined ? Math.max(1, expiresAt - Date.now()) : undefined;
    const effectiveTimeoutMs =
      configuredTimeout > 0 && remainingBudget !== undefined
        ? Math.min(configuredTimeout, remainingBudget)
        : configuredTimeout > 0
          ? configuredTimeout
          : remainingBudget;

    if (tracker && !reqOptions?.workspace && !tracker.current() && needsWorkspace(method, path)) {
      await discoverWorkspace(userSignal);
    }
    const expectedWorkspace = resolveWorkspace(reqOptions?.workspace);
    const startedGeneration = tracker?.generation;
    const checkMailbox = () => {
      const current = tracker?.current();
      if (
        tracker?.generation !== startedGeneration ||
        (current && reqOptions?.workspace && !sameWorkspaceOwner(current, reqOptions.workspace))
      ) {
        throw new WorkspaceConflictError(undefined, expectedWorkspace, current);
      }
    };
    checkMailbox();
    const shouldAttachWorkspace =
      reqOptions?.workspace !== undefined ||
      workspaceMode === "all" ||
      (method !== "get" && method !== "head") ||
      needsWorkspace(method, path);

    const buildRequestInit = (token: string | undefined): { headers: Headers; body?: BodyInit } => {
      const headers = new Headers(reqOptions?.headers);
      if (!headers.has("accept")) headers.set("accept", "application/json");
      if (!headers.has("x-mxr-protocol")) headers.set("x-mxr-protocol", String(PROTOCOL_VERSION));
      if (token && !headers.has("authorization")) {
        headers.set("Authorization", `Bearer ${token}`);
      }
      if (shouldAttachWorkspace && expectedWorkspace && !headers.has("x-mxr-workspace")) {
        headers.set("x-mxr-workspace", JSON.stringify(expectedWorkspace));
      }

      let body: BodyInit | undefined;
      if (reqOptions?.body !== undefined) {
        if (isRawBodyInit(reqOptions.body)) {
          body = reqOptions.body;
        } else {
          if (!headers.has("content-type")) {
            headers.set("content-type", "application/json");
          }
          body = JSON.stringify(reqOptions.body);
        }
      }
      return { headers, body };
    };

    const sendOnce = async (token: string | undefined): Promise<Exchange> => {
      if (options.guard) await awaitWithSignal(Promise.resolve(options.guard()), userSignal);
      checkDeadline();
      checkMailbox();
      const { headers, body } = buildRequestInit(token);
      await options.hooks?.onRequest?.({
        method: method.toUpperCase(),
        path,
        url,
        headers,
        attempt,
      });

      const timeoutController = new AbortController();
      let timer: ReturnType<typeof setTimeout> | undefined;
      if (effectiveTimeoutMs !== undefined && effectiveTimeoutMs > 0) {
        timer = setTimeout(
          () => timeoutController.abort(new BridgeTimeoutError(effectiveTimeoutMs)),
          effectiveTimeoutMs,
        );
      }
      const forwardAbort = () => timeoutController.abort(userSignal?.reason);
      if (userSignal?.aborted) forwardAbort();
      else userSignal?.addEventListener("abort", forwardAbort, { once: true });
      const release = () => {
        if (timer !== undefined) clearTimeout(timer);
        if (reqOptions?.parseAs !== "response") {
          userSignal?.removeEventListener("abort", forwardAbort);
        }
      };
      const transportError = (error: unknown): unknown => {
        if (userSignal?.aborted) return userSignal.reason ?? error;
        if (timeoutController.signal.aborted) {
          return new BridgeTimeoutError(effectiveTimeoutMs ?? 0, undefined, { cause: error });
        }
        if (isAbortError(error) || error instanceof MxrError) return error;
        return new BridgeNetworkError("Could not reach the mxr bridge.", { cause: error });
      };

      const startedAt = Date.now();
      let response: Response;
      try {
        response = await fetchImpl(url, {
          method: method.toUpperCase(),
          headers,
          body,
          signal: timeoutController.signal,
          credentials: options.credentials,
        });
      } catch (error) {
        release();
        throw transportError(error);
      }
      try {
        await options.hooks?.onResponse?.({
          method: method.toUpperCase(),
          path,
          url,
          response,
          attempt,
          durationMs: Date.now() - startedAt,
        });
        return {
          response,
          release,
          read: async (consume) => {
            try {
              return await consume();
            } catch (error) {
              throw transportError(error);
            }
          },
        };
      } catch (error) {
        release();
        throw error;
      }
    };

    let token = await resolveToken({ forceRefresh: false, signal: userSignal });
    let exchange = await sendOnce(token);
    try {
      if (
        exchange.response.status === 401 &&
        (autoLocalToken || typeof options.token === "function")
      ) {
        for (
          let authAttempt = 0;
          authAttempt < 2 && exchange.response.status === 401;
          authAttempt += 1
        ) {
          const canRetryAuth =
            (expiresAt === undefined || Date.now() < expiresAt) &&
            (sendBefore === undefined || Date.now() < sendBefore);
          if (!canRetryAuth) break;
          const rejected = exchange.response;
          const rejectedBody = await exchange.read(() => rejected.arrayBuffer());
          exchange.release();
          exchange.response = new Response(rejectedBody, rejected);
          const refreshed = await resolveToken({
            forceRefresh: true,
            rejectedToken: token,
            signal: userSignal,
          });
          if (!refreshed || refreshed === token) break;
          token = refreshed;
          exchange = await sendOnce(token);
        }
      }

      const { response, read } = exchange;
      checkMailbox();
      const observedWorkspace = observeAndCheckWorkspace(response, expectedWorkspace);
      checkMailbox();
      const readBody = async <T>(consume: () => Promise<T>): Promise<T> => {
        const body = await read(consume);
        checkMailbox();
        return body;
      };
      const parseAs = reqOptions?.parseAs ?? "json";

      if (parseAs === "response") {
        return response;
      }

      if (response.status === 403 && response.headers.get("x-mxr-tailnet-required") === "1") {
        const text = await readBody(() => response.text());
        const failure = parseBridgeError(response.status, response.statusText, text, {
          headers: response.headers,
          workspace: observedWorkspace,
        });
        throw new BridgeNetworkError("Remote mxr bridge requires a tailnet connection.", {
          cause: failure,
        });
      }

      if (!response.ok) {
        const text = await readBody(() => response.text());
        throw parseBridgeError(response.status, response.statusText, text, {
          headers: response.headers,
          workspace: observedWorkspace,
        });
      }

      if (parseAs === "blob") return await readBody(() => response.blob());
      if (parseAs === "arrayBuffer") return await readBody(() => response.arrayBuffer());
      if (parseAs === "bytes") return new Uint8Array(await readBody(() => response.arrayBuffer()));
      if (parseAs === "text") return await readBody(() => response.text());

      if (response.status === 204 || response.status === 205) return undefined;
      const contentType = response.headers.get("content-type") ?? "";
      const text = await readBody(() => response.text());
      if (!text) return undefined;
      if (!isJsonContentType(contentType)) {
        throw new MxrError(
          `Expected JSON from ${path}, received ${contentType || "no content type"}. Set parseAs to read another format.`,
          "unexpected_content_type",
        );
      }
      try {
        return JSON.parse(text);
      } catch (error) {
        throw new MxrError("Bridge returned malformed JSON.", "invalid_json", { cause: error });
      }
    } finally {
      exchange.release();
    }
  }

  async function execute(
    method: HttpMethod,
    path: string,
    reqOptions?: UntypedRequestOptions<ParseAs>,
  ): Promise<unknown> {
    try {
      return await attemptCall(method, path, reqOptions);
    } catch (error) {
      const aborted = reqOptions?.signal?.aborted || isAbortError(error);
      throw aborted || !options.mapError ? error : options.mapError(error as Error);
    }
  }

  async function attemptCall(
    method: HttpMethod,
    path: string,
    reqOptions?: UntypedRequestOptions<ParseAs>,
  ): Promise<unknown> {
    const url = `${baseUrl}${interpolatePath(
      path,
      reqOptions?.params?.path as Record<string, unknown> | undefined,
      reqOptions?.params?.query as Record<string, unknown> | undefined,
    )}`;
    const retry = resolveRetryConfig(method, options.retry, reqOptions?.retry);

    for (let attempt = 0; ; attempt += 1) {
      try {
        return await executeAttempt(method, path, url, reqOptions, attempt);
      } catch (error) {
        const normalizedError = error instanceof Error ? error : new Error(String(error));
        const aborted = reqOptions?.signal?.aborted || isAbortError(error);
        const deadlinePassed =
          reqOptions?.expiresAt !== undefined && Date.now() >= reqOptions.expiresAt;
        const willRetry =
          !aborted &&
          !deadlinePassed &&
          attempt < retry.maxRetries &&
          isRetryableError(normalizedError);

        await options.hooks?.onError?.({
          method: method.toUpperCase(),
          path,
          url,
          error: normalizedError,
          attempt,
          willRetry,
        });

        if (!willRetry) {
          throw normalizedError;
        }

        const retryAfter =
          normalizedError instanceof BridgeRequestError ? normalizedError.retryAfterMs : undefined;
        const expDelay = Math.min(retry.maxDelayMs, retry.initialDelayMs * 2 ** attempt);
        const jittered = Math.round(expDelay * (1 + random() * retry.jitterRatio));
        const delayMs =
          retryAfter !== undefined ? Math.min(retryAfter, retry.maxDelayMs) : jittered;
        await sleepAbortable(delayMs, reqOptions?.signal);
      }
    }
  }

  function typedCall<T>(
    method: HttpMethod,
    path: string,
    reqOptions?: UntypedRequestOptions<ParseAs>,
  ): Promise<T> {
    return execute(method, path, reqOptions) as Promise<T>;
  }

  const eventStreamDefaults = {
    baseUrl,
    fetch: fetchImpl,
    credentials: options.credentials,
    WebSocket: options.WebSocket,
    onWorkspace: reportWorkspace,
    tracker,
    workspace: () => (workspaceMode === "all" ? resolveWorkspace() : undefined),
    guard: options.guard,
    random,
    getToken: resolveToken,
  };

  const client: MxrClient = {
    baseUrl,
    workspaceBound: options.workspace !== undefined,
    get(path, ...args) {
      return typedCall("get", path, args[0] as UntypedRequestOptions<ParseAs> | undefined);
    },
    post(path, ...args) {
      return typedCall("post", path, args[0] as UntypedRequestOptions<ParseAs> | undefined);
    },
    put(path, ...args) {
      return typedCall("put", path, args[0] as UntypedRequestOptions<ParseAs> | undefined);
    },
    patch(path, ...args) {
      return typedCall("patch", path, args[0] as UntypedRequestOptions<ParseAs> | undefined);
    },
    del(path, ...args) {
      return typedCall("delete", path, args[0] as UntypedRequestOptions<ParseAs> | undefined);
    },
    request<T = unknown>(
      method: HttpMethod,
      path: string,
      reqOptions?: UntypedRequestOptions<ParseAs>,
    ): Promise<T> {
      return typedCall<T>(method, path, reqOptions);
    },
    requestRaw(
      method: HttpMethod,
      path: string,
      reqOptions?: Omit<UntypedRequestOptions<"response">, "parseAs">,
    ): Promise<Response> {
      return typedCall<Response>(method, path, { ...reqOptions, parseAs: "response" });
    },
    queryKey(path: PathsWithMethod<"get">, params?: Record<string, unknown>) {
      return (params === undefined ? ["mxr", path] : ["mxr", path, params]) as never;
    },
    subscribeEvents(subOptions: SubscribeOptions): EventSubscription {
      return subscribeBridgeEvents({
        ...subOptions,
        ...eventStreamDefaults,
      });
    },
    events(streamOptions: StreamOptions = {}): AsyncIterable<DaemonEvent> {
      return streamBridgeEvents({
        ...streamOptions,
        ...eventStreamDefaults,
      });
    },
    checkProtocol(checkOptions) {
      return checkBridgeProtocol(client, checkOptions);
    },
    downloadAttachment(input, downloadOptions) {
      return downloadAttachment(client, input, downloadOptions);
    },
    uploadAttachment(input, uploadOptions) {
      return uploadAttachment(client, input, uploadOptions);
    },
    previewArchive(input, previewOptions) {
      return previewArchive(client, input, previewOptions);
    },
    submitArchive(operation, submitOptions) {
      return submitArchive(client, operation, submitOptions);
    },
    waitForArchive(identity, waitOptions) {
      return waitForArchive(client, identity, waitOptions);
    },
    waitForJob(jobId, waitOptions) {
      return waitForJob(client, jobId, waitOptions);
    },
  };
  return client;
}
