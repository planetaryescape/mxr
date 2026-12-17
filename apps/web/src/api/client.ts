import {
  BridgeRequestError,
  parseBridgeError,
  parseJsonObject,
  type paths,
} from "@planetaryescape/mxr-client";
import {
  assertTarget,
  assertWorkspaceBinding,
  observeWorkspace,
  parseWorkspace,
  selectedWorkspace,
  workspaceGeneration,
  WorkspaceConflictError,
  type WorkspaceBinding,
} from "@/lib/workspaceOwner";
import createClient, { type Middleware } from "openapi-fetch";

import { tryLocalHandshake } from "@/lib/localHandshake";
import { getBridgeBaseUrl, getToken } from "@/lib/tokenStorage";
import { OFFLINE_HEADER } from "@/pwa/offlineReads";

export { BridgeRequestError };

export class UnauthorizedError extends Error {
  constructor() {
    super("Unauthorized");
    this.name = "UnauthorizedError";
  }
}

export class DaemonUnavailableError extends Error {
  constructor(options?: { cause?: unknown }) {
    super("Couldn't reach mxr's daemon. It may be stopped or restarting.", options);
    this.name = "DaemonUnavailableError";
  }
}

type ReachabilityListener = (reachable: boolean) => void;
const reachabilityListeners = new Set<ReachabilityListener>();

export function onDaemonReachability(listener: ReachabilityListener): () => void {
  reachabilityListeners.add(listener);
  return () => reachabilityListeners.delete(listener);
}

function reportReachability(reachable: boolean): void {
  for (const listener of reachabilityListeners) listener(reachable);
}

async function sendToBridge(
  path: string,
  init: RequestInit,
  target = getBridgeBaseUrl(),
  binding?: WorkspaceBinding,
): Promise<Response> {
  let res: Response;
  try {
    assertTarget(target);
    if (binding) assertWorkspaceBinding(binding);
    res = await fetch(`${target}${path}`, init);
  } catch (error) {
    if (init.signal?.aborted || error instanceof WorkspaceConflictError) throw error;
    reportReachability(false);
    throw new DaemonUnavailableError({ cause: error });
  }
  if (res.headers.get(OFFLINE_HEADER) === "1" || res.headers.get("x-mxr-tailnet-required") === "1")
    reportReachability(false);
  else if (res.status < 500) reportReachability(true);
  return res;
}

async function failureFrom(res: Response): Promise<Error> {
  const text = await res.text().catch(() => "");
  const failure = parseBridgeError(res.status, res.statusText, text);
  if (res.status === 403 && res.headers.get("x-mxr-tailnet-required") === "1") {
    return new DaemonUnavailableError({ cause: failure });
  }
  if (res.status < 500) return failure;
  if (res.headers.get(OFFLINE_HEADER) === "1") return failure;
  const isJson = parseJsonObject(text) !== null;
  const unreachable =
    failure.code === "connect" ||
    text.trim() === "" ||
    (!isJson &&
      (res.status >= 502 || text.includes("ECONNREFUSED") || text.includes("fetch failed")));
  reportReachability(!unreachable);
  return unreachable ? new DaemonUnavailableError({ cause: failure }) : failure;
}

interface RequestOwnerContext {
  target: string;
  generation: number;
  binding?: WorkspaceBinding;
}
const typedContexts = new WeakMap<Request, RequestOwnerContext>();
function observeResponseOwner(response: Response, context: RequestOwnerContext): void {
  assertTarget(context.target);
  if (context.generation !== workspaceGeneration()) throw new WorkspaceConflictError();
  const header = response.headers.get("x-mxr-workspace");
  if (header) {
    const workspace = parseWorkspace(JSON.parse(header));
    if (workspace) observeWorkspace({ target: context.target, workspace });
  }
  if (context.generation !== workspaceGeneration()) throw new WorkspaceConflictError();
  if (context.binding) assertWorkspaceBinding(context.binding);
}
const authMiddleware: Middleware = {
  async onRequest({ request }) {
    const context: RequestOwnerContext = {
      target: getBridgeBaseUrl(),
      generation: workspaceGeneration(),
      binding: request.method === "GET" ? undefined : selectedWorkspace(),
    };
    if (new URL(request.url).origin !== new URL(context.target).origin)
      throw new WorkspaceConflictError();
    let token = getToken();
    if (!token) token = await tryLocalHandshake();
    assertTarget(context.target);
    if (context.binding) assertWorkspaceBinding(context.binding);
    if (token) request.headers.set("Authorization", `Bearer ${token}`);
    if (context.binding)
      request.headers.set("x-mxr-workspace", JSON.stringify(context.binding.workspace));
    typedContexts.set(request, context);
    return request;
  },
  async onResponse({ response, request }) {
    const context = typedContexts.get(request);
    if (!context) throw new Error("Typed request lost its captured workspace context");
    observeResponseOwner(response, context);
    if (response.status === 401) {
      const recovered = await tryLocalHandshake();
      if (recovered) {
        assertTarget(context.target);
        if (context.binding) assertWorkspaceBinding(context.binding);
        const retry = new Request(request, {});
        retry.headers.set("Authorization", `Bearer ${recovered}`);
        const second = await fetch(retry);
        observeResponseOwner(second, context);
        if (second.status !== 401) return second;
      }
      throw new UnauthorizedError();
    }
    return response;
  },
};

const client = createClient<paths>({
  baseUrl: getBridgeBaseUrl(),
});

client.use(authMiddleware);

export const api = client;

export interface RawFetchOpts {
  binding?: WorkspaceBinding;
  method?: "GET" | "POST" | "PUT" | "PATCH" | "DELETE";
  body?: unknown;
  signal?: AbortSignal;
  expiresAt?: number;
}

export async function apiFetch<T>(path: string, opts: RawFetchOpts = {}): Promise<T> {
  const target = opts.binding?.target ?? getBridgeBaseUrl();
  const commandBinding =
    opts.binding ?? (opts.method && opts.method !== "GET" ? selectedWorkspace() : undefined);
  const startedGeneration = workspaceGeneration();
  assertTarget(target);
  if (commandBinding) assertWorkspaceBinding(commandBinding);
  let token = getToken();
  if (!token) token = await tryLocalHandshake();
  assertTarget(target);
  if (commandBinding) assertWorkspaceBinding(commandBinding);
  const headers = new Headers({ "content-type": "application/json" });
  if (token) headers.set("authorization", `Bearer ${token}`);
  if (commandBinding) headers.set("x-mxr-workspace", JSON.stringify(commandBinding.workspace));
  const init: RequestInit = {
    method: opts.method ?? "GET",
    headers,
    body: opts.body !== undefined ? JSON.stringify(opts.body) : undefined,
    signal: opts.signal,
  };
  const send = () => {
    if (opts.expiresAt !== undefined && Date.now() >= opts.expiresAt) {
      throw new Error("The request deadline has passed.");
    }
    return sendToBridge(path, init, target, commandBinding);
  };
  let res = await send();
  if (res.status === 401) {
    const recovered = await tryLocalHandshake();
    if (recovered) {
      headers.set("authorization", `Bearer ${recovered}`);
      res = await send();
    }
  }
  observeResponseOwner(res, { target, generation: startedGeneration, binding: commandBinding });
  if (res.status === 401) throw new UnauthorizedError();
  if (!res.ok) throw await failureFrom(res);
  if (res.status === 204) return undefined as T;
  const result = (await res.json()) as T;
  observeResponseOwner(res, { target, generation: startedGeneration, binding: commandBinding });
  return result;
}

export async function apiFetchBlob(
  path: string,
  opts: { signal?: AbortSignal } = {},
): Promise<Blob> {
  const context = { target: getBridgeBaseUrl(), generation: workspaceGeneration() };
  let token = getToken();
  if (!token) token = await tryLocalHandshake();
  assertTarget(context.target);
  const headers = new Headers();
  if (token) headers.set("authorization", `Bearer ${token}`);
  let res = await sendToBridge(path, { headers, signal: opts.signal }, context.target);
  if (res.status === 401) {
    const recovered = await tryLocalHandshake();
    if (recovered) {
      headers.set("authorization", `Bearer ${recovered}`);
      res = await sendToBridge(path, { headers, signal: opts.signal }, context.target);
    }
  }
  observeResponseOwner(res, context);
  if (res.status === 401) throw new UnauthorizedError();
  if (!res.ok) throw await failureFrom(res);
  const blob = await res.blob();
  observeResponseOwner(res, context);
  return blob;
}

export async function captureWorkspaceBinding(signal?: AbortSignal): Promise<WorkspaceBinding> {
  const target = getBridgeBaseUrl();
  const owner = apiFetch<{ workspace: unknown }>("/api/v1/mail/archive-operations/workspace", {
    signal,
  });
  owner.catch(() => undefined);
  const status = await apiFetch<{ workspace_owner_supported?: boolean }>("/api/v1/admin/status", {
    signal,
  });
  if (status.workspace_owner_supported !== true)
    throw new Error(
      "Daemon does not support durable workspace ownership; upgrade before opening private compose work",
    );
  const result = await owner;
  assertTarget(target);
  const workspace = parseWorkspace(result.workspace);
  if (!workspace)
    throw new Error("Daemon does not support durable workspace identity; upgrade before editing");
  const binding = { target, workspace };
  observeWorkspace(binding);
  return binding;
}
