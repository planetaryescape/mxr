import { DaemonUnavailableError } from "@/api/client";
import type { WorkspaceBinding } from "@/lib/workspaceOwner";

import { holdSend, releaseHeldSend } from "../api";

const DAEMON_GRACE_MS = 20_000;

type Held = "held" | "refused" | "unknown";
export type Released = "here" | "daemon" | "unreachable";

export interface HeldSend {
  ready: Promise<Held>;
  release: () => Promise<Released>;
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
    (error: unknown): Held => (error instanceof DaemonUnavailableError ? "unknown" : "refused"),
  );
  const release = async (): Promise<Released> => {
    const held = await ready;
    if (held === "refused") return "here";
    try {
      await releaseHeldSend(input.draftId, input.binding);
      return "here";
    } catch (error) {
      if (error instanceof DaemonUnavailableError) return "unreachable";
      return held === "held" ? "daemon" : "here";
    }
  };
  return { ready, release };
}
