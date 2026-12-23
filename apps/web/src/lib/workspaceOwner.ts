import {
  createWorkspaceTracker,
  parseWorkspace,
  sameWorkspaceOwner as sameOwner,
  WorkspaceConflictError as BridgeWorkspaceConflictError,
  type WorkspaceOwner,
  type WorkspaceTracker,
} from "mxr-client";
import { getBridgeBaseUrl } from "./tokenStorage";

export { parseWorkspace, sameOwner, type WorkspaceOwner };
export interface WorkspaceBinding {
  target: string;
  workspace: WorkspaceOwner;
}
export class WorkspaceConflictError extends BridgeWorkspaceConflictError {
  constructor() {
    super(
      "Selected workspace changed. Your private edits and pending outcomes remain retained; return to the original workspace to recover.",
    );
  }
}
let selectedTarget: string | undefined;
let tracker = createWorkspaceTracker();
let earlierGenerations = 0;
const listeners = new Set<() => void>();
function notifyChanged(): void {
  for (const listener of listeners) listener();
}
export function workspaceTracker(target: string): WorkspaceTracker {
  if (selectedTarget === target) return tracker;
  const moved = tracker.current() !== undefined;
  earlierGenerations += tracker.generation + (moved ? 1 : 0);
  const next = createWorkspaceTracker();
  next.subscribe(() => {
    if (tracker === next) notifyChanged();
  });
  selectedTarget = target;
  tracker = next;
  if (moved) notifyChanged();
  return next;
}
export function assertTarget(target: string): void {
  if (target !== getBridgeBaseUrl()) throw new WorkspaceConflictError();
}
export function assertWorkspaceBinding(binding: WorkspaceBinding): void {
  assertTarget(binding.target);
  const selected = selectedWorkspace();
  if (selected?.target === binding.target && !sameOwner(selected.workspace, binding.workspace))
    throw new WorkspaceConflictError();
}
export function observeWorkspace(binding: WorkspaceBinding): void {
  workspaceTracker(binding.target).observe(binding.workspace);
}
export function workspaceGeneration(): number {
  return earlierGenerations + tracker.generation;
}
export function selectedWorkspace(): WorkspaceBinding | undefined {
  const workspace = tracker.current();
  return workspace && selectedTarget !== undefined
    ? { target: selectedTarget, workspace }
    : undefined;
}
export function onWorkspaceChanged(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function resetWorkspaceOwnerForTest(): void {
  selectedTarget = undefined;
  tracker = createWorkspaceTracker();
  earlierGenerations = 0;
  listeners.clear();
}
