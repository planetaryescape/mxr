import { getPreferenceValues } from "@raycast/api";
import { readFile } from "node:fs/promises";
import { homedir } from "node:os";
import { join } from "node:path";

const DEFAULT_PORT = 42829;
const TIMEOUT_MS = 20_000;
const LOCAL_PROBE_TIMEOUT_MS = 350;

export class BridgeError extends Error {
  constructor(
    message: string,
    readonly status?: number,
  ) {
    super(message);
    this.name = "BridgeError";
  }
}

export class BridgeTimeoutError extends BridgeError {
  constructor() {
    super("mxr took too long to answer. Is a sync or reindex running?");
    this.name = "BridgeTimeoutError";
  }
}

interface SelectedRemote {
  origin: string;
  clientId: string;
  mailSecret: string;
}

type BridgeTarget =
  | { kind: "local"; base: string }
  | { kind: "remote"; base: string; bearer: string };

function dataDirectory(): string {
  const { dataDirectory } = getPreferenceValues<Preferences>();
  return (
    dataDirectory?.trim() ||
    process.env.MXR_CONFIG_DIR?.trim() ||
    join(homedir(), "Library", "Application Support", "mxr")
  );
}

async function readTrimmed(path: string): Promise<string | undefined> {
  try {
    const text = (await readFile(path, "utf8")).trim();
    return text || undefined;
  } catch {
    return undefined;
  }
}

async function readLocalPort(): Promise<number | undefined> {
  const value = await readTrimmed(join(dataDirectory(), "bridge-port"));
  const port = Number(value);
  if (value && /^\d+$/.test(value) && port > 0 && port <= 65535) {
    return port;
  }
  return undefined;
}

async function readSelectedRemote(): Promise<SelectedRemote | undefined> {
  const raw = await readTrimmed(join(dataDirectory(), "client-connection.json"));
  if (!raw) return undefined;
  try {
    const parsed = JSON.parse(raw) as {
      selected?: {
        origin?: unknown;
        client_id?: unknown;
        mail_secret?: unknown;
      } | null;
    };
    const selected = parsed?.selected;
    if (!selected || typeof selected !== "object") return undefined;
    if (
      typeof selected.origin !== "string" ||
      typeof selected.client_id !== "string" ||
      typeof selected.mail_secret !== "string"
    ) {
      return undefined;
    }
    const clientId = selected.client_id.trim();
    const mailSecret = selected.mail_secret.trim();
    if (!clientId || clientId.includes(":") || !/^[0-9a-f]{64}$/.test(mailSecret)) {
      return undefined;
    }
    const url = new URL(selected.origin.trim());
    if (
      url.protocol !== "https:" ||
      url.username ||
      url.password ||
      url.pathname !== "/" ||
      url.search ||
      url.hash
    ) {
      return undefined;
    }
    return { origin: url.origin, clientId, mailSecret };
  } catch {
    return undefined;
  }
}

async function isLocalBridgeReachable(base: string, signal?: AbortSignal): Promise<boolean> {
  const timeout = AbortSignal.timeout(LOCAL_PROBE_TIMEOUT_MS);
  try {
    const response = await fetch(`${base}/api/v1/health`, {
      method: "GET",
      signal: signal ? AbortSignal.any([signal, timeout]) : timeout,
    });
    return response.ok;
  } catch {
    signal?.throwIfAborted();
    return false;
  }
}

async function resolveTarget(signal?: AbortSignal): Promise<BridgeTarget> {
  const [selected, port] = await Promise.all([readSelectedRemote(), readLocalPort()]);
  if (selected) {
    if (port !== undefined) {
      const localBase = `http://127.0.0.1:${port}`;
      if (await isLocalBridgeReachable(localBase, signal)) {
        return { kind: "local", base: localBase };
      }
    }
    return {
      kind: "remote",
      base: selected.origin,
      bearer: `${selected.clientId}:${selected.mailSecret}`,
    };
  }
  if (port !== undefined) {
    return { kind: "local", base: `http://127.0.0.1:${port}` };
  }
  if (getPreferenceValues<Preferences>().dataDirectory?.trim()) {
    throw new BridgeError(
      "Check the mxr data folder in Raycast settings and start mxr for that profile.",
    );
  }
  return { kind: "local", base: `http://127.0.0.1:${DEFAULT_PORT}` };
}

export async function bridgeBase(): Promise<string> {
  return (await resolveTarget()).base;
}

export async function webBase(): Promise<string> {
  const target = await resolveTarget();
  return target.kind === "remote"
    ? target.base
    : target.base.replace("127.0.0.1", "mxr.localhost");
}

let cachedToken: { key: string; value: string } | undefined;

async function token(base: string, signal?: AbortSignal, rejected?: string): Promise<string> {
  const dir = dataDirectory();
  const key = `${dir}\0${base}`;
  if (cachedToken && cachedToken.key === key && cachedToken.value !== rejected) {
    return cachedToken.value;
  }
  const fromFile = await readTrimmed(join(dir, "bridge-token"));
  if (fromFile && fromFile !== rejected) {
    cachedToken = { key, value: fromFile };
    return fromFile;
  }
  const response = await send(`${base}/api/v1/auth/local-token`, { method: "GET", signal });
  if (!response.ok) {
    cachedToken = undefined;
    throw new BridgeError(
      "mxr rejected the bridge token and did not hand over a new one. Check the data directory in this extension's preferences.",
      response.status,
    );
  }
  const body = (await response.json()) as { token?: string };
  if (!body.token) throw new BridgeError("mxr returned an empty bridge token.");
  cachedToken = { key, value: body.token };
  return body.token;
}

async function send(
  url: string,
  init: RequestInit,
  unreachableMessage?: string,
): Promise<Response> {
  const timeout = AbortSignal.timeout(TIMEOUT_MS);
  try {
    return await fetch(url, {
      ...init,
      signal: init.signal ? AbortSignal.any([init.signal, timeout]) : timeout,
    });
  } catch (error) {
    init.signal?.throwIfAborted();
    if (error instanceof Error && error.name === "TimeoutError") {
      throw new BridgeTimeoutError();
    }
    throw new BridgeError(
      unreachableMessage ?? "mxr is not running. Start it with `mxr daemon` or open the mxr app.",
    );
  }
}

export interface RequestOptions {
  method?: "GET" | "POST" | "DELETE";
  body?: unknown;
  headers?: Record<string, string>;
  signal?: AbortSignal;
}

export async function request<T>(path: string, options: RequestOptions = {}): Promise<T> {
  const target = await resolveTarget(options.signal);
  const attempt = async (bearer: string) =>
    send(
      `${target.base}${path}`,
      {
        method: options.method ?? (options.body === undefined ? "GET" : "POST"),
        headers: {
          Authorization: `Bearer ${bearer}`,
          ...(options.body === undefined ? {} : { "Content-Type": "application/json" }),
          ...options.headers,
        },
        body: options.body === undefined ? undefined : JSON.stringify(options.body),
        signal: options.signal,
      },
      target.kind === "remote"
        ? `Could not reach the remote mxr host at ${target.base}. Check your connection or run \`mxr connect\`.`
        : undefined,
    );
  if (target.kind === "remote") {
    const response = await attempt(target.bearer);
    if (response.status === 401) {
      throw new BridgeError(
        "The remote mxr host rejected this paired connection. Run `mxr connect` and approve this device on the host.",
        401,
      );
    }
    if (!response.ok) throw new BridgeError(await failure(response), response.status);
    return (await response.json()) as T;
  }
  const first = await token(target.base, options.signal);
  let response = await attempt(first);
  if (response.status === 401) {
    response = await attempt(await token(target.base, options.signal, first));
  }
  if (!response.ok) throw new BridgeError(await failure(response), response.status);
  return (await response.json()) as T;
}

async function failure(response: Response): Promise<string> {
  const text = await response.text();
  try {
    const body = JSON.parse(text) as { error?: string; message?: string };
    return body.error ?? body.message ?? `mxr answered ${response.status}`;
  } catch {
    return text.trim() || `mxr answered ${response.status}`;
  }
}
