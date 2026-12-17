import {
  parseWorkspace,
  sameWorkspaceOwner as sameOwner,
  type WorkspaceOwner,
} from "@planetaryescape/mxr-client";
import { getBridgeBaseUrl } from "./tokenStorage";

export { parseWorkspace, sameOwner, type WorkspaceOwner };
export interface WorkspaceBinding {
  target: string;
  workspace: WorkspaceOwner;
}
export class WorkspaceConflictError extends Error {
  readonly code = "workspace_conflict";
  constructor() {
    super(
      "Selected workspace changed. Your private edits and pending outcomes remain retained; return to the original workspace to recover.",
    );
  }
}
let selected: WorkspaceBinding | undefined;
let generation = 0;
const listeners = new Set<() => void>();
export function assertTarget(target: string): void {
  if (target !== getBridgeBaseUrl()) throw new WorkspaceConflictError();
}
export function assertWorkspaceBinding(binding: WorkspaceBinding): void {
  assertTarget(binding.target);
  if (selected?.target === binding.target && !sameOwner(selected.workspace, binding.workspace))
    throw new WorkspaceConflictError();
}
export function observeWorkspace(binding: WorkspaceBinding): void {
  const changed =
    selected != null &&
    (selected.target !== binding.target || !sameOwner(selected.workspace, binding.workspace));
  selected = binding;
  if (changed) {
    generation += 1;
    for (const listener of listeners) listener();
  }
}
export function workspaceGeneration(): number {
  return generation;
}
export function selectedWorkspace(): WorkspaceBinding | undefined {
  return selected;
}
export function onWorkspaceChanged(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function resetWorkspaceOwnerForTest(): void {
  selected = undefined;
  generation = 0;
  listeners.clear();
}
