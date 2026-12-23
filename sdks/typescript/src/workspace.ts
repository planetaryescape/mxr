import type { components } from "./generated.js";

/** Identifies a daemon mailbox workspace and its current recovery generation. */
export type WorkspaceOwner = components["schemas"]["ArchiveWorkspaceData"];

/**
 * Remembers which mailbox the bridge serves. Pass one as the client's `workspace` when the app follows the
 * bridge, as a browser app does. When the mailbox changes, calls that started before the change reject with
 * `WorkspaceConflictError` and event streams reconnect without their old cursor.
 */
export interface WorkspaceTracker {
  /** The mailbox seen last, if any. */
  current(): WorkspaceOwner | undefined;
  /** Number of times the mailbox has changed. */
  readonly generation: number;
  /** Records the mailbox that the bridge reported. */
  observe(workspace: WorkspaceOwner): void;
  /** Calls `listener` after each change. The first observation is not a change. */
  subscribe(listener: () => void): () => void;
}

/** Creates a {@link WorkspaceTracker}, empty or starting from a mailbox that is already known. */
export function createWorkspaceTracker(initial?: WorkspaceOwner): WorkspaceTracker {
  const listeners = new Set<() => void>();
  let current = initial;
  let generation = 0;
  return {
    current: () => current,
    get generation() {
      return generation;
    },
    observe(workspace) {
      const changed = current !== undefined && !sameWorkspaceOwner(current, workspace);
      current = workspace;
      if (!changed) return;
      generation += 1;
      for (const listener of [...listeners]) listener();
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

/** Result of parsing an `X-Mxr-Workspace` response header. */
export type WorkspaceHeaderParseResult =
  | { ok: true; workspace?: WorkspaceOwner }
  | { ok: false; raw: string };

/** Returns true when two workspace owners match on both workspace ID and recovery generation. */
export function sameWorkspaceOwner(a: WorkspaceOwner, b: WorkspaceOwner): boolean {
  return a.workspace_id === b.workspace_id && a.recovery_generation === b.recovery_generation;
}

/** Validates and normalizes an unknown value into a {@link WorkspaceOwner}. */
export function parseWorkspace(value: unknown): WorkspaceOwner | undefined {
  if (
    typeof value !== "object" ||
    value === null ||
    !("workspace_id" in value) ||
    !("recovery_generation" in value) ||
    typeof value.workspace_id !== "string" ||
    typeof value.recovery_generation !== "string"
  ) {
    return undefined;
  }
  const workspaceId = value.workspace_id.trim();
  const recoveryGeneration = value.recovery_generation.trim();
  if (!workspaceId || !recoveryGeneration) {
    return undefined;
  }
  return {
    workspace_id: workspaceId,
    recovery_generation: recoveryGeneration,
  };
}

/** Parses an `X-Mxr-Workspace` HTTP header value, distinguishing absent headers from malformed JSON. */
export function parseWorkspaceHeader(raw: string | null): WorkspaceHeaderParseResult {
  if (raw === null) return { ok: true, workspace: undefined };
  const trimmed = raw.trim();
  if (!trimmed) return { ok: false, raw };
  try {
    const parsed: unknown = JSON.parse(trimmed);
    const workspace = parseWorkspace(parsed);
    if (!workspace) return { ok: false, raw };
    return { ok: true, workspace };
  } catch {
    return { ok: false, raw };
  }
}
