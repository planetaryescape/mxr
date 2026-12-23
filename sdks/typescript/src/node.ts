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
export { createLocalMxrClient, type CreateLocalMxrClientOptions } from "./local.js";
export { connectMxr, type ConnectMxrOptions, type MxrConnection } from "./connection.js";
export {
  MxrConnectionError,
  isMxrConnectionError,
  type MxrConnectionErrorCode,
} from "./errors.js";
