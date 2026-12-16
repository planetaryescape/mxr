import { describe, expect, test } from "vitest";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { readFileSync } from "node:fs";

import {
  EXPECTED_IPC_PROTOCOL_VERSION,
  MIN_SUPPORTED_IPC_PROTOCOL_VERSION,
  evaluateProtocolCompatibility,
  isIpcProtocolCompatible,
} from "./protocolCompatibility";

describe("protocol compatibility", () => {
  test.each([4, 11])("requires an update from the protocol %i bridge", (protocolVersion) => {
    expect(evaluateProtocolCompatibility({ protocol_version: protocolVersion })).toMatchObject({
      actualProtocol: protocolVersion,
      requiredProtocol: EXPECTED_IPC_PROTOCOL_VERSION,
      detail: "mxr Web needs a compatible bridge before it can safely use daemon APIs.",
    });
  });

  test("accepts compatible protocol ranges and falls back to exact match without min_protocol_version", () => {
    expect(
      evaluateProtocolCompatibility({ protocol_version: EXPECTED_IPC_PROTOCOL_VERSION }),
    ).toBeUndefined();
    expect(
      evaluateProtocolCompatibility({
        protocol_version: EXPECTED_IPC_PROTOCOL_VERSION + 1,
        min_protocol_version: EXPECTED_IPC_PROTOCOL_VERSION,
      }),
    ).toBeUndefined();
    expect(
      evaluateProtocolCompatibility({
        protocol_version: EXPECTED_IPC_PROTOCOL_VERSION + 1,
      }),
    ).toMatchObject({
      kind: "mismatch",
      actualProtocol: EXPECTED_IPC_PROTOCOL_VERSION + 1,
      requiredProtocol: EXPECTED_IPC_PROTOCOL_VERSION,
    });
    expect(
      evaluateProtocolCompatibility({
        protocol_version: EXPECTED_IPC_PROTOCOL_VERSION + 2,
        min_protocol_version: EXPECTED_IPC_PROTOCOL_VERSION + 1,
      }),
    ).toMatchObject({
      kind: "mismatch",
      actualProtocol: EXPECTED_IPC_PROTOCOL_VERSION + 2,
      requiredProtocol: EXPECTED_IPC_PROTOCOL_VERSION,
    });
    expect(
      evaluateProtocolCompatibility({
        protocol_version: EXPECTED_IPC_PROTOCOL_VERSION,
        min_protocol_version: EXPECTED_IPC_PROTOCOL_VERSION + 1,
      }),
    ).toMatchObject({
      kind: "mismatch",
      actualProtocol: EXPECTED_IPC_PROTOCOL_VERSION,
      requiredProtocol: EXPECTED_IPC_PROTOCOL_VERSION,
    });

    expect(isIpcProtocolCompatible(37, 36, 36, 36)).toBe(true);
    expect(isIpcProtocolCompatible(36, 36, 37, 36)).toBe(true);
    expect(isIpcProtocolCompatible(36, 36, 37, 37)).toBe(false);
    expect(isIpcProtocolCompatible(37, 36, 35, 34)).toBe(false);
  });

  test("matches the Rust IPC protocol constants", () => {
    const testDir = dirname(fileURLToPath(import.meta.url));
    const protocolLib = resolve(testDir, "../../../..", "crates/protocol/src/lib.rs");
    const source = readFileSync(protocolLib, "utf8");
    const currentMatch = source.match(/pub const IPC_PROTOCOL_VERSION: u32 = (\d+);/);
    const minMatch = source.match(/pub const MIN_COMPATIBLE_IPC_PROTOCOL_VERSION: u32 = (\d+);/);

    expect(currentMatch?.[1]).toBe(String(EXPECTED_IPC_PROTOCOL_VERSION));
    expect(minMatch?.[1]).toBe(String(MIN_SUPPORTED_IPC_PROTOCOL_VERSION));
  });
});
