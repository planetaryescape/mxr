import { BridgeRequestError, UnauthorizedError } from "@/api/client";
import { WorkspaceConflictError, type WorkspaceBinding } from "@/lib/workspaceOwner";

import { holdSend, isSendHeld, releaseHeldSend } from "../api";

const DAEMON_GRACE_MS = 20_000;
const RETRY_MS = 2_000;

type Held = "held" | "refused" | "unknown";
export type Released = "here" | "daemon" | "stopped" | "refused" | "unsure" | "unreachable";

export interface HeldSend {
  ready: Promise<Held>;
  claim: () => Promise<Released | "held">;
  release: () => Promise<Released>;
  stop: () => Promise<Released>;
  releaseWhenBack: () => Promise<Released>;
}

function refusedBy(error: unknown): number | null {
  if (!(error instanceof BridgeRequestError) || error instanceof UnauthorizedError) return null;
  return error.status >= 400 && error.status < 500 ? error.status : null;
}

export function wasStopped(error: unknown): boolean {
  return error instanceof BridgeRequestError && error.code === "send_not_scheduled";
}

export function changedElsewhere(error: unknown): boolean {
  return error instanceof BridgeRequestError && error.code === "draft_revision_conflict";
}

export async function stillHeld(draftId: string, binding?: WorkspaceBinding): Promise<boolean> {
  try {
    return await isSendHeld(draftId, binding);
  } catch {
    return false;
  }
}

export async function askToStop(
  draftId: string,
  binding?: WorkspaceBinding,
  held: Held = "unknown",
): Promise<Released> {
  try {
    await releaseHeldSend(draftId, binding);
    return "here";
  } catch (error) {
    const status = refusedBy(error);
    if (status === 404) return held === "held" ? "stopped" : "here";
    if (status === 422) return "daemon";
    if (status !== null || error instanceof WorkspaceConflictError) return "refused";
    return held === "held" ? "unreachable" : "unsure";
  }
}

function noAnswer(released: Released): boolean {
  return released === "unreachable" || released === "unsure";
}

async function askWhenBack(ask: () => Promise<Released>): Promise<Released> {
  await new Promise((resolve) => setTimeout(resolve, RETRY_MS));
  const released = await ask();
  return noAnswer(released) ? askWhenBack(ask) : released;
}

export async function askUntilAnswered(ask: () => Promise<Released>): Promise<Released> {
  const released = await ask();
  return noAnswer(released) ? askWhenBack(ask) : released;
}

export function holdInDaemon(input: {
  draftId: string;
  expectedRevision: number;
  windowSeconds: number;
  binding?: WorkspaceBinding;
}): HeldSend {
  const sendAt = new Date(Date.now() + input.windowSeconds * 1000 + DAEMON_GRACE_MS);
  const ready = holdSend({ ...input, sendAt }).then(
    (): Held => "held",
    (error: unknown): Held => (refusedBy(error) === null ? "unknown" : "refused"),
  );
  const release = async (): Promise<Released> => {
    const held = await ready;
    return held === "refused" ? "here" : askToStop(input.draftId, input.binding, held);
  };
  const claim = async (): Promise<Released | "held"> => {
    const held = await ready;
    if (held === "held" && (await stillHeld(input.draftId, input.binding))) return "held";
    const released = await release();
    if (released !== "refused") return released;
    return held === "held" ? "unreachable" : "unsure";
  };
  return {
    ready,
    claim,
    release,
    stop: () => askUntilAnswered(release),
    releaseWhenBack: () => askWhenBack(release),
  };
}
