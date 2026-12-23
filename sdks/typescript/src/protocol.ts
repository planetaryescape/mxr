/** Bridge protocol version that this package speaks. Sent as `X-Mxr-Protocol` on every request. */
export const PROTOCOL_VERSION = 39;
/** Oldest bridge protocol version that this package can use. */
export const MIN_PROTOCOL_VERSION = 36;

/** Returns true when the local SDK protocol range overlaps the remote daemon or bridge range. */
export function isProtocolCompatible(
  remoteVersion: number,
  remoteMinVersion: number = remoteVersion,
  localVersion: number = PROTOCOL_VERSION,
  localMinVersion: number = MIN_PROTOCOL_VERSION,
): boolean {
  if (
    !Number.isInteger(remoteVersion) ||
    !Number.isInteger(remoteMinVersion) ||
    !Number.isInteger(localVersion) ||
    !Number.isInteger(localMinVersion)
  ) {
    return false;
  }
  return (
    localMinVersion <= localVersion &&
    remoteMinVersion <= remoteVersion &&
    remoteMinVersion <= localVersion &&
    localMinVersion <= remoteVersion
  );
}
