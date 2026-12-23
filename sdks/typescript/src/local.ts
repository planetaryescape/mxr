import {
  createMxrClient,
  type BoundWorkspaceOption,
  type MxrClient,
  type MxrClientOptions,
  type TokenProviderContext,
} from "./client.js";
import {
  discoverLocalBridge,
  readBridgeToken,
  readBridgeTokenFile,
  resolveBridgeSource,
  type LocalBridgeDiscoveryOptions,
} from "./discovery.js";
import { fetchLocalToken } from "./localToken.js";

/** Options for {@link createLocalMxrClient}, combining local discovery and client configuration. */
export type CreateLocalMxrClientOptions = LocalBridgeDiscoveryOptions &
  Omit<MxrClientOptions, "baseUrl">;

/**
 * Discovers the active local mxr bridge on disk and returns a typed client that refreshes rotated tokens on 401.
 * Always uses the daemon on this machine. Use {@link connectMxr} to follow the mailbox selected with `mxr connect`.
 */
export async function createLocalMxrClient(
  options: CreateLocalMxrClientOptions & BoundWorkspaceOption,
): Promise<MxrClient<true>>;
export async function createLocalMxrClient(
  options?: CreateLocalMxrClientOptions,
): Promise<MxrClient>;
export async function createLocalMxrClient(
  options: CreateLocalMxrClientOptions = {},
): Promise<MxrClient> {
  const {
    configDir,
    bridgePortPath,
    bridgeTokenPath,
    instance,
    env,
    platform,
    homeDir,
    strictPermissions,
    ...clientOptions
  } = options;

  const discoveryOptions: LocalBridgeDiscoveryOptions = {
    configDir,
    bridgePortPath,
    bridgeTokenPath,
    instance,
    env,
    platform,
    homeDir,
    strictPermissions,
  };

  const discovered = await discoverLocalBridge(discoveryOptions);
  const autoLocalToken = clientOptions.autoLocalToken ?? true;
  const { tokenPath: explicitTokenPath } = resolveBridgeSource(discoveryOptions);

  const handshakeTimeoutMs = Math.min(clientOptions.timeoutMs || 10_000, 10_000);

  let currentToken = discovered.token;

  const dynamicTokenProvider = async (
    context: TokenProviderContext,
  ): Promise<string | undefined> => {
    if (!context.forceRefresh && currentToken && currentToken !== context.rejectedToken) {
      return currentToken;
    }

    let diskToken: string | undefined;
    if (explicitTokenPath) {
      diskToken = await readBridgeTokenFile(explicitTokenPath, { strictPermissions });
    } else if (discovered.configDir) {
      diskToken = await readBridgeToken(discovered.configDir, { strictPermissions });
    }

    if (diskToken && diskToken !== context.rejectedToken) {
      currentToken = diskToken;
      return diskToken;
    }

    if (!autoLocalToken) {
      currentToken = undefined;
      return undefined;
    }

    const handshake = await fetchLocalToken(discovered.baseUrl, {
      fetch: clientOptions.fetch,
      credentials: clientOptions.credentials,
      timeoutMs: handshakeTimeoutMs,
    });
    currentToken = handshake;
    return handshake;
  };

  return createMxrClient({
    ...clientOptions,
    baseUrl: discovered.baseUrl,
    token: clientOptions.token ?? dynamicTokenProvider,
    autoLocalToken,
  });
}
