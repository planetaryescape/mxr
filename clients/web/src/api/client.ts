import {
  BridgeRequestError,
  createMxrClient,
  isBridgeTimeoutError,
  isBridgeUnavailableError,
  isWorkspaceConflictError,
  type MxrClient,
  type WorkspaceTracker,
} from "mxr-sdk";

import { tryLocalHandshake } from "@/lib/localHandshake";
import { getBridgeBaseUrl, getToken } from "@/lib/tokenStorage";
import {
  assertTarget,
  assertWorkspaceBinding,
  parseWorkspace,
  WorkspaceConflictError,
  workspaceTracker,
  type WorkspaceBinding,
  type WorkspaceOwner,
} from "@/lib/workspaceOwner";
import { OFFLINE_HEADER } from "@/pwa/offlineReads";

import { fetchWithFirstReads } from "./firstReads";

export { BridgeRequestError, BridgeUnauthorizedError as UnauthorizedError } from "mxr-sdk";

export class DaemonUnavailableError extends Error {
  constructor(options?: { cause?: unknown }) {
    super("mxr isn't running, or it is restarting.", options);
    this.name = "DaemonUnavailableError";
  }
}

export class NoAnswerError extends Error {
  constructor(options?: { cause?: unknown }) {
    super("mxr didn't answer in time.", options);
    this.name = "NoAnswerError";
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

function reportResponse(response: Response): void {
  if (response.headers.get("x-mxr-tailnet-required") === "1") return;
  if (response.headers.get(OFFLINE_HEADER) === "1") reportReachability(false);
  else if (response.status < 500) reportReachability(true);
}

function reportFailure(error: Error): void {
  if (isBridgeUnavailableError(error)) reportReachability(false);
  else if (error instanceof BridgeRequestError && error.status >= 500) {
    if (error.headers?.get(OFFLINE_HEADER) !== "1") reportReachability(true);
  }
}

function toAppError(error: Error): Error {
  if (isBridgeUnavailableError(error)) return new DaemonUnavailableError({ cause: error });
  if (isBridgeTimeoutError(error) && error.timeoutMs > 0)
    return new NoAnswerError({ cause: error });
  if (isWorkspaceConflictError(error)) return new WorkspaceConflictError();
  return error;
}

let leaving = false;
if (typeof window !== "undefined") {
  window.addEventListener("pagehide", () => (leaving = true));
  window.addEventListener("pageshow", () => (leaving = false));
}

const send: typeof globalThis.fetch = (input, init) =>
  fetchWithFirstReads(input, leaving ? { ...init, keepalive: true } : init);

function connect(target: string, tracker: WorkspaceTracker): MxrClient<true> {
  return createMxrClient({
    baseUrl: target,
    fetch: send,
    autoLocalToken: false,
    token: ({ forceRefresh }) =>
      forceRefresh ? tryLocalHandshake() : (getToken() ?? tryLocalHandshake()),
    workspace: tracker,
    guard: () => assertTarget(target),
    timeoutMs: 0,
    retry: { maxRetries: 0 },
    mapError: toAppError,
    hooks: {
      onResponse: ({ response }) => reportResponse(response),
      onError: ({ error }) => reportFailure(error),
    },
  });
}

let connection: { tracker: WorkspaceTracker; client: MxrClient<true> } | undefined;

export function mxr(): MxrClient<true> {
  const target = getBridgeBaseUrl();
  const tracker = workspaceTracker(target);
  if (connection?.tracker !== tracker) connection = { tracker, client: connect(target, tracker) };
  return connection.client;
}

const askForStatus = () => mxr().get("/api/v1/admin/status");

let statusRead: { target: string; answer: ReturnType<typeof askForStatus> } | undefined;

export function readDaemonStatus(): ReturnType<typeof askForStatus> {
  const target = getBridgeBaseUrl();
  if (statusRead?.target === target) return statusRead.answer;
  const read = {
    target,
    answer: askForStatus().finally(() => {
      if (statusRead === read) statusRead = undefined;
    }),
  };
  statusRead = read;
  return read.answer;
}

export function ownerOf(binding: WorkspaceBinding): WorkspaceOwner {
  assertWorkspaceBinding(binding);
  return binding.workspace;
}

export async function captureWorkspaceBinding(signal?: AbortSignal): Promise<WorkspaceBinding> {
  const target = getBridgeBaseUrl();
  const [owner, status] = await Promise.all([
    mxr().get("/api/v1/mail/archive-operations/workspace", { signal }),
    mxr().get("/api/v1/admin/status", { signal }),
  ]);
  if (status.workspace_owner_supported !== true)
    throw new Error("This version of mxr is too old for writing here. Update mxr first.");
  assertTarget(target);
  const workspace = parseWorkspace(owner.workspace);
  if (!workspace)
    throw new Error("This version of mxr is too old for writing here. Update mxr first.");
  workspaceTracker(target).observe(workspace);
  return { target, workspace };
}
