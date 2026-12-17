import {
  createMxrClient,
  type MxrClient,
  type MxrClientOptions,
  type TokenProviderContext,
} from "./client.js";
import {
  discoverLocalBridge,
  readBridgeToken,
  readBridgeTokenFile,
  type LocalBridgeDiscoveryOptions,
} from "./discovery.js";
import { fetchLocalToken } from "./localToken.js";

export {
  defaultBridgeConfigDirs,
  discoverLocalBridge,
  readBridgePort,
  readBridgePortFile,
  readBridgePortFileSync,
  readBridgePortSync,
  readBridgeToken,
  readBridgeTokenFile,
  resolveLocalBridgeUrlSync,
  type BridgePlatform,
  type LocalBridgeConnection,
  type LocalBridgeDiscoveryOptions,
} from "./discovery.js";

/** Options for {@link createLocalMxrClient}, combining local discovery and client configuration. */
export type CreateLocalMxrClientOptions = LocalBridgeDiscoveryOptions &
  Omit<MxrClientOptions, "baseUrl">;

/** Discovers the active local mxr bridge on disk and returns a typed client that refreshes rotated tokens on 401. */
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
  const resolvedEnv = env ?? process.env;
  const explicitTokenPath = bridgeTokenPath?.trim() || resolvedEnv.MXR_BRIDGE_TOKEN_PATH?.trim();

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
      signal: context.signal,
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
