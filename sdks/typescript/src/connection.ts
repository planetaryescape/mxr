import { constants as fsConstants } from "node:fs";
import { open } from "node:fs/promises";
import { join } from "node:path";

import { createMxrClient, type MxrClient, type MxrClientOptions, type Schemas } from "./client.js";
import {
  defaultBridgeConfigDirs,
  resolveBridgeSource,
  type LocalBridgeDiscoveryOptions,
} from "./discovery.js";
import {
  MxrConnectionError,
  MxrError,
  isBridgeNetworkError,
  isBridgeRequestError,
  isBridgeTimeoutError,
  isBridgeUnauthorizedError,
  isMxrConnectionError,
  isMxrError,
  parseJsonObject,
} from "./errors.js";
import { createLocalMxrClient } from "./local.js";
import { isProtocolCompatible } from "./protocol.js";
import { parseWorkspace, sameWorkspaceOwner, type WorkspaceOwner } from "./workspace.js";

const OWN_HOST_PROBE_TIMEOUT_MS = 1_000;
const STATE_FILE = "client-connection.json";
const INSPECT_HINT = `Keep ${STATE_FILE} and inspect it with \`mxr connect --status\`.`;

/** Options for {@link connectMxr}. The connection sets the URL, token, workspace and guard itself. */
export type ConnectMxrOptions = LocalBridgeDiscoveryOptions &
  Omit<
    MxrClientOptions,
    "baseUrl" | "token" | "autoLocalToken" | "workspace" | "workspaceMode" | "guard"
  > & {
    /** Cancels opening the connection. It does not affect later calls. */
    signal?: AbortSignal | undefined;
  };

/** The mailbox that mxr currently uses, on this machine or on a paired remote host. */
export interface MxrConnection {
  /** `"local"` for a daemon on this machine, `"remote"` for a paired host. */
  readonly kind: "local" | "remote";
  /** True when a pairing is selected and this machine's own daemon serves that mailbox. */
  readonly ownHost: boolean;
  /** Client bound to {@link MxrConnection.workspace}. */
  readonly client: MxrClient<true>;
  /** Mailbox that every call belongs to. */
  readonly workspace: WorkspaceOwner;
  readonly baseUrl: string;
  /** Address of the mxr web app, or undefined when the host does not serve it. */
  readonly webUrl: string | undefined;
  /** Permissions of this pairing, or undefined for a local daemon, which has them all. */
  readonly capabilities: readonly Schemas["RemoteCapability"][] | undefined;
  /** Rejects with `selection_changed` after someone selects another mailbox. Every call and event stream runs it. */
  assertCurrent(): Promise<void>;
}

interface SelectedRemote {
  origin: string;
  clientId: string;
  hostId: string;
  workspace: WorkspaceOwner;
  capabilities: string[];
  mailSecret: string;
}

interface ConnectionState {
  generation: number;
  selected?: SelectedRemote;
}

type ClientOptions = Omit<ConnectMxrOptions, keyof LocalBridgeDiscoveryOptions | "signal">;

interface OpenContext {
  discovery: LocalBridgeDiscoveryOptions;
  clientOptions: ClientOptions;
  signal: AbortSignal | undefined;
  assertCurrent: () => Promise<void>;
}

function invalidState(message: string, cause?: unknown): MxrConnectionError {
  return new MxrConnectionError("invalid_connection_state", message, "remote", { cause });
}

function parseSelected(raw: unknown): SelectedRemote {
  const invalid = () => invalidState(`Saved mxr connection state is invalid. ${INSPECT_HINT}`);
  if (typeof raw !== "object" || raw === null) throw invalid();
  const fields = new Map<string, unknown>(Object.entries(raw));
  const text = (name: string, fallback?: string): string => {
    const value = fields.get(name) ?? fallback;
    if (typeof value !== "string") throw invalid();
    return value.trim();
  };

  const clientId = text("client_id");
  const mailSecret = text("mail_secret");
  if (!clientId || clientId.includes(":") || !/^[0-9a-f]{64}$/.test(mailSecret)) throw invalid();

  let url: URL;
  try {
    url = new URL(text("origin"));
  } catch (error) {
    if (isMxrConnectionError(error)) throw error;
    throw invalidState(`Saved mxr connection has an invalid remote URL. ${INSPECT_HINT}`, error);
  }
  const bare = !url.username && !url.password && url.pathname === "/" && !url.search && !url.hash;
  if (url.protocol !== "https:" || !bare) {
    throw invalidState(
      `Saved mxr connection needs an HTTPS origin with no path or credentials. ${INSPECT_HINT}`,
    );
  }

  const capabilities = fields.get("capabilities") ?? ["mail_read"];
  if (
    !Array.isArray(capabilities) ||
    !capabilities.every((grant): grant is string => typeof grant === "string" && !!grant.trim())
  ) {
    throw invalid();
  }

  return {
    origin: url.origin,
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

async function readState(dir: string): Promise<ConnectionState> {
  const path = join(dir, STATE_FILE);
  let raw: string;
  try {
    const file = await open(path, fsConstants.O_RDONLY | (fsConstants.O_NOFOLLOW ?? 0));
    try {
      raw = await file.readFile("utf8");
    } finally {
      await file.close();
    }
  } catch (error) {
    if (error instanceof Error && "code" in error && error.code === "ENOENT") {
      return { generation: 0 };
    }
    throw invalidState(`Could not read ${path}. Check its permissions.`, error);
  }
  const state = parseJsonObject(raw);
  const generation = state?.generation ?? 0;
  if (!state || typeof generation !== "number" || !Number.isInteger(generation) || generation < 0) {
    throw invalidState(`Saved mxr connection state is invalid. ${INSPECT_HINT}`);
  }
  return state.selected == null
    ? { generation }
    : { generation, selected: parseSelected(state.selected) };
}

function sameState(a: ConnectionState, b: ConnectionState): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function openFailure(
  error: unknown,
  target: "local" | "remote",
  baseUrl: string | undefined,
): unknown {
  if (!isMxrError(error) || isMxrConnectionError(error)) return error;
  const where = target === "remote" ? `the remote mxr host at ${baseUrl}` : "mxr on this machine";
  const options = { cause: error, baseUrl };
  if (error.code === "bridge_port_not_found") {
    return new MxrConnectionError("bridge_port_not_found", error.message, target, options);
  }
  if (isBridgeNetworkError(error) || isBridgeTimeoutError(error)) {
    return new MxrConnectionError("unreachable", `Could not reach ${where}.`, target, options);
  }
  if (isBridgeUnauthorizedError(error)) {
    const next = target === "remote" ? " Pair again with `mxr connect`." : "";
    const message = `The credentials for ${where} were rejected.${next}`;
    return new MxrConnectionError("unauthorized", message, target, options);
  }
  if (target === "remote" && isBridgeRequestError(error) && !error.payload) {
    if (error.status === 404) {
      const message = `${baseUrl} does not serve the mxr HTTP API. Update the host or restart \`mxr serve\` with \`--public-origin ${baseUrl}\`.`;
      return new MxrConnectionError("remote_http_unavailable", message, target, options);
    }
    if (error.status === 503) {
      return new MxrConnectionError("remote_stopping", `Mail is stopped on ${where}.`, target, options);
    }
  }
  return new MxrConnectionError("request_failed", error.message, target, options);
}

async function readWorkspace(client: MxrClient, signal?: AbortSignal): Promise<WorkspaceOwner> {
  const reply = await client.get("/api/v1/mail/archive-operations/workspace", { signal });
  const workspace = parseWorkspace(reply?.workspace);
  if (!workspace) throw new MxrError("Bridge returned an invalid workspace.", "invalid_workspace");
  return workspace;
}

async function openLocal(context: OpenContext, ownHost: boolean): Promise<MxrConnection> {
  const { discovery, clientOptions, signal, assertCurrent } = context;
  let bound: WorkspaceOwner | undefined;
  let baseUrl: string | undefined;
  try {
    const client = await createLocalMxrClient({
      ...clientOptions,
      ...discovery,
      workspace: () => bound,
      workspaceMode: "all",
      guard: assertCurrent,
    });
    baseUrl = client.baseUrl;
    const workspace = await readWorkspace(client, signal);
    bound = workspace;
    return {
      kind: "local",
      ownHost,
      client: client as MxrClient<true>,
      workspace,
      baseUrl,
      webUrl: baseUrl.replace("//127.0.0.1", "//mxr.localhost"),
      capabilities: undefined,
      assertCurrent,
    };
  } catch (error) {
    signal?.throwIfAborted();
    throw openFailure(error, "local", baseUrl);
  }
}

async function openOwnHost(
  context: OpenContext,
  selected: SelectedRemote,
): Promise<MxrConnection | undefined> {
  if (!selected.hostId || !parseWorkspace(selected.workspace)) return undefined;
  const timeout = AbortSignal.timeout(OWN_HOST_PROBE_TIMEOUT_MS);
  const signal = context.signal ? AbortSignal.any([context.signal, timeout]) : timeout;
  try {
    const local = await openLocal({ ...context, signal }, true);
    return sameWorkspaceOwner(local.workspace, selected.workspace) ? local : undefined;
  } catch (error) {
    context.signal?.throwIfAborted();
    if (isMxrConnectionError(error) && error.code === "selection_changed") throw error;
    return undefined;
  }
}

interface VerifiedRemote {
  workspace: WorkspaceOwner;
  capabilities: readonly Schemas["RemoteCapability"][];
  webEnabled: boolean;
}

function mismatch(baseUrl: string): MxrConnectionError {
  return new MxrConnectionError(
    "remote_mismatch",
    "The remote mxr host, workspace or grants no longer match this pairing. Pair again with `mxr connect`.",
    "remote",
    { baseUrl },
  );
}

async function verifyRemote(
  client: MxrClient,
  selected: SelectedRemote,
  signal: AbortSignal | undefined,
): Promise<VerifiedRemote> {
  const { baseUrl } = client;
  const expected = selected.workspace;
  const matches = (workspace: WorkspaceOwner) =>
    (!expected.workspace_id || workspace.workspace_id === expected.workspace_id) &&
    (!expected.recovery_generation ||
      workspace.recovery_generation === expected.recovery_generation);

  let ready: Partial<Schemas["RemoteReadyResponse"]> | undefined;
  try {
    ready = await client.get("/api/v1/remote/ready", { signal });
  } catch (error) {
    const undecodable =
      isMxrError(error) &&
      (error.code === "invalid_json" || error.code === "unexpected_content_type");
    if (!undecodable && !(isBridgeRequestError(error) && error.status === 404)) throw error;
    if (!undecodable) {
      const workspace = await readWorkspace(client, signal);
      if (!matches(workspace)) throw mismatch(baseUrl);
      return {
        workspace,
        capabilities: selected.capabilities as Schemas["RemoteCapability"][],
        webEnabled: true,
      };
    }
  }

  if (
    !ready ||
    typeof ready.protocol_version !== "number" ||
    !Number.isInteger(ready.protocol_version) ||
    !isProtocolCompatible(
      ready.protocol_version,
      ready.min_protocol_version ?? ready.protocol_version,
    )
  ) {
    throw new MxrConnectionError(
      "remote_incompatible",
      `The remote mxr host at ${baseUrl} returned an incompatible readiness reply. Update mxr on both machines.`,
      "remote",
      { baseUrl },
    );
  }
  if (ready.accepting_mail === false) {
    throw new MxrConnectionError(
      "remote_stopping",
      `The remote mxr host at ${baseUrl} is stopping.`,
      "remote",
      { baseUrl },
    );
  }
  const workspace = parseWorkspace(ready.workspace);
  const granted: unknown = ready.capabilities;
  if (
    !workspace ||
    !matches(workspace) ||
    ready.client_id !== selected.clientId ||
    (selected.hostId && ready.host_id !== selected.hostId) ||
    !Array.isArray(granted) ||
    !selected.capabilities.every((grant) => granted.includes(grant))
  ) {
    throw mismatch(baseUrl);
  }
  return {
    workspace,
    capabilities: ready.capabilities ?? [],
    webEnabled: ready.web_enabled !== false,
  };
}

async function openRemote(context: OpenContext, selected: SelectedRemote): Promise<MxrConnection> {
  const { clientOptions, signal, assertCurrent } = context;
  let bound: WorkspaceOwner | undefined;
  const client = createMxrClient({
    ...clientOptions,
    baseUrl: selected.origin,
    token: `${selected.clientId}:${selected.mailSecret}`,
    autoLocalToken: false,
    workspace: () => bound,
    workspaceMode: "all",
    guard: assertCurrent,
  });
  try {
    const { workspace, capabilities, webEnabled } = await verifyRemote(client, selected, signal);
    bound = workspace;
    return {
      kind: "remote",
      ownHost: false,
      client: client as MxrClient<true>,
      workspace,
      baseUrl: client.baseUrl,
      webUrl: webEnabled ? client.baseUrl : undefined,
      capabilities,
      assertCurrent,
    };
  } catch (error) {
    throw openFailure(error, "remote", client.baseUrl);
  }
}

/**
 * Opens the mailbox that mxr itself uses: the paired remote host selected with `mxr connect`, or the local daemon.
 * The client never moves to another mailbox. When the selection changes, calls fail with `selection_changed`.
 * `MXR_BRIDGE_URL` or an explicit port path opens that bridge directly and ignores any pairing.
 */
export async function connectMxr(options: ConnectMxrOptions = {}): Promise<MxrConnection> {
  const {
    configDir,
    bridgePortPath,
    bridgeTokenPath,
    instance,
    env,
    platform,
    homeDir,
    strictPermissions,
    signal,
    ...clientOptions
  } = options;
  const discovery: LocalBridgeDiscoveryOptions = {
    configDir,
    bridgePortPath,
    bridgeTokenPath,
    instance,
    env,
    platform,
    homeDir,
    strictPermissions,
  };
  signal?.throwIfAborted();

  const { url, portPath } = resolveBridgeSource(discovery);
  if (url || portPath) {
    return await openLocal(
      { discovery, clientOptions, signal, assertCurrent: async () => {} },
      false,
    );
  }

  const stateDir = defaultBridgeConfigDirs(discovery)[0] ?? "";
  const state = await readState(stateDir);
  const { selected } = state;
  const assertCurrent = async () => {
    if (sameState(await readState(stateDir), state)) return;
    throw new MxrConnectionError(
      "selection_changed",
      "The selected mxr mailbox changed. Connect again to use the new one.",
      selected ? "remote" : "local",
    );
  };
  const context: OpenContext = { discovery, clientOptions, signal, assertCurrent };

  const connection = selected
    ? ((await openOwnHost(context, selected)) ?? (await openRemote(context, selected)))
    : await openLocal(context, false);
  await assertCurrent();
  return connection;
}
