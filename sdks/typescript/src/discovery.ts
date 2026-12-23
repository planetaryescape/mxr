import { constants as fsConstants, lstatSync, openSync, closeSync, readSync, fstatSync } from "node:fs";
import { lstat, open } from "node:fs/promises";
import { homedir } from "node:os";
import { isAbsolute, join } from "node:path";

import { MxrError } from "./errors.js";

const DEFAULT_BRIDGE_PORT = 42829;
const MAX_CONTROL_FILE_BYTES = 4096;

/** Operating system platform identifier used to locate default mxr config directories. */
export type BridgePlatform = "darwin" | "linux" | "win32" | (string & {});

/**
 * Options for discovering the local mxr bridge port and bearer token files on disk.
 * `configDir` ignores every `MXR_*` location in `env`. `bridgePortPath` ignores `MXR_BRIDGE_URL`.
 */
export interface LocalBridgeDiscoveryOptions {
  /** Explicit mxr profile config directory containing `bridge-port` and `bridge-token`. */
  configDir?: string | undefined;
  /** Explicit path to the `bridge-port` file. Overrides directory discovery. */
  bridgePortPath?: string | undefined;
  /** Explicit path to the `bridge-token` file. Overrides directory discovery. */
  bridgeTokenPath?: string | undefined;
  /** Profile instance name (defaults to `MXR_INSTANCE` or `"mxr"`). */
  instance?: string | undefined;
  /** Environment variable map (defaults to `process.env`). */
  env?: Record<string, string | undefined> | undefined;
  /** Target platform override for directory resolution. */
  platform?: BridgePlatform | undefined;
  /** Home directory override for directory resolution. */
  homeDir?: string | undefined;
  /** When true on Unix, refuses to read token files with group or world permission bits set. */
  strictPermissions?: boolean | undefined;
}

/** Discovered local bridge endpoint and optional bearer token read from disk. */
export interface LocalBridgeConnection {
  baseUrl: string;
  port: number;
  configDir?: string;
  token?: string;
}

function parsePort(raw: string | undefined): number | undefined {
  if (!raw) return undefined;
  const trimmed = raw.trim();
  if (!/^\d+$/.test(trimmed)) return undefined;
  const port = Number.parseInt(trimmed, 10);
  return Number.isInteger(port) && port > 0 && port <= 65_535 ? port : undefined;
}

async function readSafeSmallFile(
  filePath: string,
  strictPermissions = false,
): Promise<string | undefined> {
  try {
    const linkStat = await lstat(filePath);
    if (linkStat.isSymbolicLink() || !linkStat.isFile()) return undefined;
    if (linkStat.size > MAX_CONTROL_FILE_BYTES) return undefined;
    const flags = fsConstants.O_RDONLY | (fsConstants.O_NOFOLLOW ?? 0);
    const handle = await open(filePath, flags);
    try {
      const stat = await handle.stat();
      if (!stat.isFile() || stat.size > MAX_CONTROL_FILE_BYTES) return undefined;
      if (strictPermissions && process.platform !== "win32" && (stat.mode & 0o077) !== 0) {
        return undefined;
      }
      const buffer = Buffer.alloc(stat.size);
      const { bytesRead } = await handle.read(buffer, 0, stat.size, 0);
      const trimmed = buffer.subarray(0, bytesRead).toString("utf8").trim();
      return trimmed.length > 0 ? trimmed : undefined;
    } finally {
      await handle.close();
    }
  } catch {
    return undefined;
  }
}

function readSafeSmallFileSync(filePath: string): string | undefined {
  try {
    const linkStat = lstatSync(filePath);
    if (linkStat.isSymbolicLink() || !linkStat.isFile()) return undefined;
    if (linkStat.size > MAX_CONTROL_FILE_BYTES) return undefined;
    const flags = fsConstants.O_RDONLY | (fsConstants.O_NOFOLLOW ?? 0);
    const fd = openSync(filePath, flags);
    try {
      const stat = fstatSync(fd);
      if (!stat.isFile() || stat.size > MAX_CONTROL_FILE_BYTES) return undefined;
      const buffer = Buffer.alloc(stat.size);
      const bytesRead = readSync(fd, buffer, 0, stat.size, 0);
      const trimmed = buffer.subarray(0, bytesRead).toString("utf8").trim();
      return trimmed.length > 0 ? trimmed : undefined;
    } finally {
      closeSync(fd);
    }
  } catch {
    return undefined;
  }
}

/** Returns the candidate mxr profile config directories for the given platform and environment. */
export function defaultBridgeConfigDirs(options: LocalBridgeDiscoveryOptions = {}): string[] {
  const env = options.env ?? process.env;
  const explicitDir = options.configDir?.trim() || env.MXR_CONFIG_DIR?.trim();
  if (explicitDir) return [explicitDir];

  const platform = options.platform ?? process.platform;
  const home = options.homeDir ?? homedir();
  const instance = options.instance?.trim() || env.MXR_INSTANCE?.trim() || "mxr";
  const dirs: string[] = [];

  if (platform === "darwin") {
    dirs.push(join(home, "Library", "Application Support", instance));
  } else if (platform === "win32") {
    const appData = env.APPDATA?.trim() || join(home, "AppData", "Roaming");
    dirs.push(join(appData, instance));
  } else {
    const xdgConfig = env.XDG_CONFIG_HOME?.trim();
    if (xdgConfig && isAbsolute(xdgConfig)) {
      dirs.push(join(xdgConfig, instance));
    }
    dirs.push(join(home, ".config", instance));
  }

  const fallback = join(home, ".config", instance);
  if (!dirs.includes(fallback)) dirs.push(fallback);
  return dirs;
}

/** Reads a validated TCP port from an explicit `bridge-port` file path, rejecting symlinks and oversized files. */
export async function readBridgePortFile(filePath: string): Promise<number | undefined> {
  return parsePort(await readSafeSmallFile(filePath));
}

/** Synchronously reads a validated TCP port from an explicit `bridge-port` file path. */
export function readBridgePortFileSync(filePath: string): number | undefined {
  return parsePort(readSafeSmallFileSync(filePath));
}

/** Reads `bridge-port` inside a config directory. */
export async function readBridgePort(dir: string): Promise<number | undefined> {
  return await readBridgePortFile(join(dir, "bridge-port"));
}

/** Synchronously reads `bridge-port` inside a config directory. */
export function readBridgePortSync(dir: string): number | undefined {
  return readBridgePortFileSync(join(dir, "bridge-port"));
}

/** Reads a bridge bearer token from an explicit `bridge-token` file path, rejecting symlinks. */
export async function readBridgeTokenFile(
  filePath: string,
  options?: { strictPermissions?: boolean },
): Promise<string | undefined> {
  return await readSafeSmallFile(filePath, options?.strictPermissions ?? false);
}

/** Reads `bridge-token` inside a config directory. */
export async function readBridgeToken(
  dir: string,
  options?: { strictPermissions?: boolean },
): Promise<string | undefined> {
  return await readBridgeTokenFile(join(dir, "bridge-token"), options);
}

interface BridgeSource {
  url?: string;
  portPath?: string;
  tokenPath?: string;
  chosenPort?: string;
}

/** Decides which location wins: options first, then the environment, then the default directories. */
export function resolveBridgeSource(options: LocalBridgeDiscoveryOptions = {}): BridgeSource {
  const env = options.env ?? process.env;
  const configDir = options.configDir?.trim();
  const optionPortPath = options.bridgePortPath?.trim();
  const fromEnv = (name: string) => (configDir ? undefined : env[name]?.trim()) || undefined;
  const portPath = optionPortPath || fromEnv("MXR_BRIDGE_PORT_PATH");
  const instance = options.instance?.trim() || env.MXR_INSTANCE?.trim() || "mxr";
  const chosenProfile = configDir || env.MXR_CONFIG_DIR?.trim() || instance !== "mxr";
  return {
    url: optionPortPath ? undefined : fromEnv("MXR_BRIDGE_URL"),
    portPath,
    tokenPath: options.bridgeTokenPath?.trim() || fromEnv("MXR_BRIDGE_TOKEN_PATH"),
    chosenPort:
      portPath ??
      (chosenProfile ? join(defaultBridgeConfigDirs(options)[0] ?? "", "bridge-port") : undefined),
  };
}

function portOrDefault(port: number | undefined, chosenPort: string | undefined): number {
  if (port !== undefined) return port;
  if (chosenPort === undefined) return DEFAULT_BRIDGE_PORT;
  throw new MxrError(
    `No valid bridge port at ${chosenPort}. Start mxr for that profile.`,
    "bridge_port_not_found",
  );
}

/**
 * Synchronously resolves the local bridge base URL from environment overrides or `bridge-port` on disk.
 * Throws `bridge_port_not_found` in the same cases as {@link discoverLocalBridge}.
 */
export function resolveLocalBridgeUrlSync(options: LocalBridgeDiscoveryOptions = {}): string {
  const { url, portPath, chosenPort } = resolveBridgeSource(options);
  if (url) return url.replace(/\/+$/, "");

  let port: number | undefined;
  if (portPath) {
    port = readBridgePortFileSync(portPath);
  } else {
    for (const dir of defaultBridgeConfigDirs(options)) {
      port = readBridgePortSync(dir);
      if (port !== undefined) break;
    }
  }
  return `http://127.0.0.1:${portOrDefault(port, chosenPort)}`;
}

/**
 * Discovers the local bridge URL, port, config directory, and bearer token without leaking local tokens to remote URLs.
 * Throws `bridge_port_not_found` when a profile chosen by path or by instance name has no valid port, so it never reaches another profile's daemon.
 */
export async function discoverLocalBridge(
  options: LocalBridgeDiscoveryOptions = {},
): Promise<LocalBridgeConnection> {
  const {
    url: explicitUrl,
    portPath: explicitPortPath,
    tokenPath: explicitTokenPath,
    chosenPort,
  } = resolveBridgeSource(options);
  const strictPermissions = options.strictPermissions ?? false;
  const dirs = defaultBridgeConfigDirs(options);

  if (explicitUrl) {
    const parsedUrl = new URL(explicitUrl);
    const urlPort = parsedUrl.port
      ? Number.parseInt(parsedUrl.port, 10)
      : parsedUrl.protocol === "https:"
        ? 443
        : 80;
    const token = explicitTokenPath
      ? await readBridgeTokenFile(explicitTokenPath, { strictPermissions })
      : undefined;
    return { baseUrl: parsedUrl.href.replace(/\/+$/, ""), port: urlPort, token };
  }

  let matchedDir: string | undefined;
  let port: number | undefined;

  if (explicitPortPath) {
    port = await readBridgePortFile(explicitPortPath);
  } else {
    for (const dir of dirs) {
      const candidate = await readBridgePort(dir);
      if (candidate !== undefined) {
        port = candidate;
        matchedDir = dir;
        break;
      }
    }
  }

  const resolvedPort = portOrDefault(port, chosenPort);
  const baseUrl = `http://127.0.0.1:${resolvedPort}`;

  let token: string | undefined;
  if (explicitTokenPath) {
    token = await readBridgeTokenFile(explicitTokenPath, { strictPermissions });
  } else if (matchedDir) {
    token = await readBridgeToken(matchedDir, { strictPermissions });
  } else if (!explicitPortPath) {
    for (const dir of dirs) {
      const candidate = await readBridgeToken(dir, { strictPermissions });
      if (candidate) {
        token = candidate;
        matchedDir = dir;
        break;
      }
    }
  }

  return {
    baseUrl,
    port: resolvedPort,
    configDir: matchedDir ?? dirs[0],
    token,
  };
}
