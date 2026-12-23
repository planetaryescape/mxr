import { mxr, ownerOf } from "@/api/client";
import type { WorkspaceBinding } from "@/lib/workspaceOwner";
import type { ComposeAssistRequest, ComposeAssistResponse } from "./types";

export function requestComposeAssist(
  request: ComposeAssistRequest,
  binding: WorkspaceBinding,
): Promise<ComposeAssistResponse> {
  return mxr().post("/api/v1/mail/compose/assist", {
    body: request,
    workspace: ownerOf(binding),
  });
}
