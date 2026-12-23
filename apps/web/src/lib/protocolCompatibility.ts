import { MIN_PROTOCOL_VERSION, PROTOCOL_VERSION } from "mxr-client";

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
      if (health.protocol_version === PROTOCOL_VERSION) return undefined;
    } else if (
      typeof health.min_protocol_version === "number" &&
      Number.isInteger(health.min_protocol_version) &&
      isIpcProtocolCompatible(
        PROTOCOL_VERSION,
        MIN_PROTOCOL_VERSION,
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
    requiredProtocol: PROTOCOL_VERSION,
    updateSteps: buildProtocolUpdateSteps(),
    detail: "mxr Web needs a compatible bridge before it can safely use daemon APIs.",
  };
}
