export const EXPECTED_IPC_PROTOCOL_VERSION = 39;
export const MIN_SUPPORTED_IPC_PROTOCOL_VERSION = 36;

export interface BridgeHealthResponse {
  status?: string;
  service?: string;
  protocol_version?: number;
  min_protocol_version?: number;
}

export interface ProtocolMismatch {
  kind: "mismatch";
  actualProtocol: number | null;
  requiredProtocol: number;
  updateSteps: string[];
  detail: string;
}

export function buildProtocolUpdateSteps(): string[] {
  return ["brew upgrade mxr", "rerun ./install.sh", "git pull && cargo install --path . --locked"];
}

export function isIpcProtocolCompatible(
  localCurrent: number,
  localMin: number,
  remoteCurrent: number,
  remoteMin: number,
): boolean {
  return (
    localMin <= localCurrent &&
    remoteMin <= remoteCurrent &&
    remoteMin <= localCurrent &&
    localMin <= remoteCurrent
  );
}

export function evaluateProtocolCompatibility(
  health: BridgeHealthResponse,
): ProtocolMismatch | undefined {
  if (typeof health.protocol_version === "number" && Number.isInteger(health.protocol_version)) {
    if (health.min_protocol_version === undefined) {
      if (health.protocol_version === EXPECTED_IPC_PROTOCOL_VERSION) return undefined;
    } else if (
      typeof health.min_protocol_version === "number" &&
      Number.isInteger(health.min_protocol_version) &&
      isIpcProtocolCompatible(
        EXPECTED_IPC_PROTOCOL_VERSION,
        MIN_SUPPORTED_IPC_PROTOCOL_VERSION,
        health.protocol_version,
        health.min_protocol_version,
      )
    ) {
      return undefined;
    }
  }

  return {
    kind: "mismatch",
    actualProtocol: typeof health.protocol_version === "number" ? health.protocol_version : null,
    requiredProtocol: EXPECTED_IPC_PROTOCOL_VERSION,
    updateSteps: buildProtocolUpdateSteps(),
    detail: "mxr Web needs a compatible bridge before it can safely use daemon APIs.",
  };
}
