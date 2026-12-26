import { toast } from "sonner";

import { DaemonUnavailableError } from "@/api/client";

export function announceChangeFailure(title: string, error: unknown): void {
  if (error instanceof DaemonUnavailableError) {
    toast.warning("Not sure that was saved", {
      description: "mxr stopped answering. This page shows what was saved as soon as mxr is back.",
    });
    return;
  }
  toast.error(title, { description: error instanceof Error ? error.message : String(error) });
}
