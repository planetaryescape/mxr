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
  IPC_MAX_FRAME_BYTES,
  connectMxrIpc,
  defaultDaemonSocketPaths,
  parseIpcAddress,
  type ConnectMxrIpcOptions,
  type IpcCallOptions,
  type IpcClientKind,
  type IpcRemoteAuth,
  type IpcRequest,
  type IpcStreamEventsOptions,
  type IpcSubscribeEventsOptions,
  type IpcTlsOptions,
  type IpcUploadAttachmentInput,
  type MxrIpcClient,
  type ParsedIpcAddress,
} from "./ipc.js";
export {
  MxrConnectionError,
  MxrIpcError,
  ProtocolMismatchError,
  isMxrConnectionError,
  isMxrIpcError,
  isProtocolMismatchError,
  type MxrConnectionErrorCode,
} from "./errors.js";
