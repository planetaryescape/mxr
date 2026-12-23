import { createMxrClient } from "mxr-client";

import type { BridgeHealthResponse } from "@/lib/protocolCompatibility";
import { getBridgeBaseUrl } from "@/lib/tokenStorage";

function isObjectRecord(value: unknown): value is {
  status?: unknown;
  service?: unknown;
  protocol_version?: unknown;
  min_protocol_version?: unknown;
} {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

export async function fetchBridgeHealth(signal?: AbortSignal): Promise<BridgeHealthResponse> {
  const bridge = createMxrClient({
    baseUrl: getBridgeBaseUrl(),
    autoLocalToken: false,
    retry: { maxRetries: 0 },
  });
  const payload: unknown = await bridge.get("/api/v1/health", { signal });
  if (!isObjectRecord(payload)) throw new Error("Invalid bridge health response");

  const protocolVersion = payload.protocol_version;
  const minProtocolVersion = payload.min_protocol_version;
  const status = payload.status;
  const service = payload.service;
  if (
    protocolVersion !== undefined &&
    (typeof protocolVersion !== "number" || !Number.isInteger(protocolVersion))
  ) {
    throw new Error("Invalid bridge protocol version");
  }
  if (
    minProtocolVersion !== undefined &&
    (typeof minProtocolVersion !== "number" || !Number.isInteger(minProtocolVersion))
  ) {
    throw new Error("Invalid bridge minimum protocol version");
  }
  if (status !== undefined && typeof status !== "string") {
    throw new Error("Invalid bridge health status");
  }
  if (service !== undefined && typeof service !== "string") {
    throw new Error("Invalid bridge health service");
  }

  return {
    status,
    service,
    protocol_version: protocolVersion,
    min_protocol_version: minProtocolVersion,
  };
}
