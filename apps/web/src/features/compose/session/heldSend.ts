import { BridgeRequestError, UnauthorizedError } from "@/api/client";
import type { WorkspaceBinding } from "@/lib/workspaceOwner";

import { holdSend, releaseHeldSend } from "../api";

const DAEMON_GRACE_MS = 20_000;
const RETRY_MS = 2_000;
const RETRIES = 150;

type Held = "held" | "refused" | "unknown";
export type Released = "here" | "daemon" | "stopped" | "unsure" | "unreachable";

export interface HeldSend {
  ready: Promise<Held>;
  release: () => Promise<Released>;
  releaseWhenBack: () => Promise<Released>;
}

function refusedBy(error: unknown): number | null {
  if (!(error instanceof BridgeRequestError) || error instanceof UnauthorizedError) return null;
  return error.status >= 400 && error.status < 500 ? error.status : null;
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
  const releaseWhenBack = async (left = RETRIES): Promise<Released> => {
    await new Promise((resolve) => setTimeout(resolve, RETRY_MS));
    const released = await release();
    const away = released === "unreachable" || released === "unsure";
    return away && left > 1 ? releaseWhenBack(left - 1) : released;
  };
  return { ready, release, releaseWhenBack };
}
