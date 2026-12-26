import { BridgeRequestError, UnauthorizedError } from "@/api/client";
import type { WorkspaceBinding } from "@/lib/workspaceOwner";

import { holdSend, isSendHeld, releaseHeldSend } from "../api";

const DAEMON_GRACE_MS = 20_000;
const RETRY_MS = 2_000;
const RETRIES = 150;

type Held = "held" | "refused" | "unknown";
export type Released = "here" | "daemon" | "stopped" | "unsure" | "unreachable";

export interface HeldSend {
  ready: Promise<Held>;
  claim: () => Promise<Released | "held">;
  release: () => Promise<Released>;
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
    if (held === "refused") return "here";
    try {
      await releaseHeldSend(input.draftId, input.binding);
      return "here";
    } catch (error) {
      const status = refusedBy(error);
      if (status === 404) return held === "held" ? "stopped" : "here";
      if (status === 422) return "daemon";
      return held === "held" ? "unreachable" : "unsure";
    }
  };
  const claim = async (): Promise<Released | "held"> =>
    (await ready) === "held" && (await stillHeld(input.draftId, input.binding))
      ? "held"
      : release();
  const releaseWhenBack = async (left = RETRIES): Promise<Released> => {
    await new Promise((resolve) => setTimeout(resolve, RETRY_MS));
    const released = await release();
    const away = released === "unreachable" || released === "unsure";
    return away && left > 1 ? releaseWhenBack(left - 1) : released;
  };
  return { ready, claim, release, releaseWhenBack };
}
