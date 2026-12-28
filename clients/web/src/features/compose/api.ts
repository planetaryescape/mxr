import {
  assertWorkspaceBinding,
  selectedWorkspace,
  WorkspaceConflictError,
  type WorkspaceBinding,
} from "@/lib/workspaceOwner";
import { captureWorkspaceBinding, mxr, ownerOf } from "@/api/client";
import { getBridgeBaseUrl } from "@/lib/tokenStorage";
import type { components } from "@/api/generated";

export interface ComposeFrontmatter {
  to: string;
  cc: string;
  bcc: string;
  subject: string;
  from: string;
  attach: string[];
}

export interface ComposeIssue {
  severity: "error" | "warning" | string;
  message: string;
}

export type ComposeSession = components["schemas"]["ComposeSessionData"] & {
  workspace?: WorkspaceBinding["workspace"] | null;
  binding?: WorkspaceBinding;
};
export type ComposeSessionResponse = Omit<
  components["schemas"]["ComposeSessionResponse"],
  "session"
> & { session: ComposeSession; retainedSnapshot?: boolean };

export type RuntimeAccount = components["schemas"]["AccountSummaryData"];

export type AccountsResponse = { accounts: RuntimeAccount[] };

export type ComposeAttachmentUploadResponse =
  components["schemas"]["ComposeAttachmentUploadResponse"];

export type ComposeKind = "new" | "reply" | "reply_all" | "forward";

export type ComposeDraftIntent = components["schemas"]["DraftIntent"];

export type InviteReplyAction = "accept" | "tentative" | "decline";

export type ComposeSessionKind = ComposeKind | "invite_reply";

export async function startComposeSession(
  kind: ComposeSessionKind,
  messageId?: string,
  inviteAction?: InviteReplyAction,
): Promise<ComposeSessionResponse> {
  await Promise.allSettled(discards);
  return withCurrentOwner((binding) =>
    ownedSession(binding, (workspace) =>
      mxr().post("/api/v1/mail/compose/session", {
        workspace,
        body: {
          kind,
          message_id: messageId,
          ...(kind === "invite_reply" && inviteAction ? { action: inviteAction } : {}),
        },
      }),
    ),
  );
}

export async function restoreComposeSession(
  draftId: string,
  original?: WorkspaceBinding,
): Promise<ComposeSessionResponse> {
  const restore = (binding: WorkspaceBinding) =>
    ownedSession(binding, (workspace) =>
      mxr().post("/api/v1/mail/compose/session/restore", {
        workspace,
        body: { draft_id: draftId },
      }),
    );
  return original ? restore(original) : withCurrentOwner(restore);
}

export function setComposeAudience(input: {
  draftPath: string;
  draftId: string;
  replyAll: boolean;
  expectedRevision: number;
  dryRun: boolean;
}): Promise<ComposeSessionResponse> {
  return ownedSession(requireComposeBinding(input.draftPath), (workspace) =>
    mxr().post("/api/v1/mail/compose/session/audience", {
      workspace,
      body: {
        draft_path: input.draftPath,
        draft_id: input.draftId,
        reply_all: input.replyAll,
        expected_revision: input.expectedRevision,
        dry_run: input.dryRun,
      },
    }),
  );
}

export function refreshComposeSession(
  draftPath: string,
  expectedAttachments?: string[],
): Promise<ComposeSessionResponse> {
  return ownedSession(requireComposeBinding(draftPath), (workspace) =>
    mxr().post("/api/v1/mail/compose/session/refresh", {
      workspace,
      body: {
        draft_path: draftPath,
        expected_attachments: expectedAttachments,
      },
    }),
  );
}

export function updateComposeSession(input: {
  retryRecovery?: boolean;
  accountId?: string;
  draftPath: string;
  frontmatter: ComposeFrontmatter;
  body: string;
  expectedRevision?: number | null;
}): Promise<ComposeSessionResponse> {
  return mxr().post("/api/v1/mail/compose/session/update", {
    workspace: composeOwner(input.draftPath),
    body: {
      retry_recovery: input.retryRecovery ?? false,
      draft_path: input.draftPath,
      account_id: input.accountId,
      to: input.frontmatter.to,
      cc: input.frontmatter.cc,
      bcc: input.frontmatter.bcc,
      subject: input.frontmatter.subject,
      from: input.frontmatter.from,
      attach: input.frontmatter.attach,
      body: input.body,
      expected_revision: input.expectedRevision,
    },
  });
}

export type ContactSuggestion = components["schemas"]["ContactSuggestion"];

export async function fetchContactsAutocomplete(
  q: string,
  limit = 8,
): Promise<ContactSuggestion[]> {
  const data = await mxr().get("/api/v1/mail/contacts/autocomplete", {
    params: { query: { q, limit } },
  });
  return (data.contacts ?? []).filter((contact) => typeof contact.email === "string");
}

export type ComposeSendResponse = components["schemas"]["ComposeSessionSendResponse"];

export function sendComposeSession(
  draftPath: string,
  accountId: string,
  overrideSafetyToken?: string,
  expectedRevision?: number | null,
  operationId?: string,
  onlyIfHeld = false,
): Promise<ComposeSendResponse> {
  return mxr().post("/api/v1/mail/compose/session/send", {
    workspace: composeOwner(draftPath),
    body: {
      operation_id: operationId,
      draft_path: draftPath,
      account_id: accountId,
      expected_revision: expectedRevision,
      only_if_held: onlyIfHeld,
      ...(overrideSafetyToken ? { override_safety_token: overrideSafetyToken } : {}),
    },
  });
}

export type DraftSafetyIssue = components["schemas"]["DraftSafetyIssue"];

export type DraftSafetyReport = components["schemas"]["DraftSafetyReport"];

export function checkComposeSafety(
  draftPath: string,
  accountId: string,
  expectedRevision?: number | null,
): Promise<{ report: DraftSafetyReport }> {
  return mxr().post("/api/v1/mail/compose/session/safety-check", {
    workspace: composeOwner(draftPath),
    body: {
      draft_path: draftPath,
      account_id: accountId,
      expected_revision: expectedRevision,
    },
  });
}

export interface SuggestedCollaborator {
  email: string;
  display_name?: string | null;
  reason: string;
  confidence: string;
}

export function suggestComposeCollaborators(
  draftPath: string,
  accountId: string,
): Promise<{ suggestions: SuggestedCollaborator[] }> {
  return mxr().post("/api/v1/mail/compose/session/collaborators", {
    workspace: composeOwner(draftPath),
    body: { draft_path: draftPath, account_id: accountId },
  });
}

export function scheduleComposeSession(input: {
  draftPath: string;
  accountId: string;
  draftId?: string;
  expectedRevision?: number | null;
  sendAt: Date;
}): Promise<components["schemas"]["ScheduledComposeResponse"]> {
  return mxr().post("/api/v1/mail/compose/session/schedule", {
    workspace: composeOwner(input.draftPath),
    body: {
      draft_path: input.draftPath,
      account_id: input.accountId,
      draft_id: input.draftId,
      expected_revision: input.expectedRevision,
      send_at: input.sendAt.toISOString(),
    },
  });
}

export function setAutoReminder(
  sentMessageId: string,
  remindAt: Date,
  binding?: WorkspaceBinding,
): Promise<unknown> {
  return mxr().post("/api/v1/mail/reminders", {
    workspace: binding && ownerOf(binding),
    body: { sent_message_id: sentMessageId, remind_at: remindAt.toISOString() },
  });
}

export function cancelAutoReminder(
  sentMessageId: string,
  binding?: WorkspaceBinding,
): Promise<unknown> {
  return mxr().del("/api/v1/mail/reminders/{message_id}", {
    params: { path: { message_id: sentMessageId } },
    workspace: binding && ownerOf(binding),
  });
}

export function cancelScheduledSend(draftId: string): Promise<unknown> {
  return mxr().del("/api/v1/mail/scheduled-sends/{draft_id}", {
    params: { path: { draft_id: draftId } },
  });
}

export function holdSend(input: {
  draftId: string;
  expectedRevision: number;
  sendAt: Date;
  binding?: WorkspaceBinding;
}): Promise<unknown> {
  return mxr().post("/api/v1/mail/scheduled-sends", {
    workspace: input.binding && ownerOf(input.binding),
    body: {
      draft_id: input.draftId,
      expected_revision: input.expectedRevision,
      send_at: input.sendAt.toISOString(),
      managed_attachments_reviewed: true,
      undo_window: true,
    },
  });
}

export async function isSendHeld(draftId: string, binding?: WorkspaceBinding): Promise<boolean> {
  const response = await mxr().get("/api/v1/mail/scheduled-sends", {
    workspace: binding && ownerOf(binding),
  });
  return (response.sends ?? []).some((send) => send.draft_id === draftId);
}

const RELEASE_ANSWER_MS = 20_000;

export function releaseHeldSend(draftId: string, binding?: WorkspaceBinding): Promise<unknown> {
  return mxr().del("/api/v1/mail/scheduled-sends/{draft_id}", {
    params: { path: { draft_id: draftId }, query: { undo_window: true } },
    workspace: binding && ownerOf(binding),
    timeoutMs: RELEASE_ANSWER_MS,
  });
}

export function saveComposeSession(
  draftPath: string,
  accountId: string,
  draftId?: string,
  expectedRevision?: number | null,
): Promise<components["schemas"]["SavedDraftResponse"]> {
  return mxr().post("/api/v1/mail/compose/session/save", {
    workspace: composeOwner(draftPath),
    body: {
      draft_path: draftPath,
      account_id: accountId,
      save_to_server: true,
      expected_revision: expectedRevision,
      draft_id: draftId,
    },
  });
}

const discards = new Set<Promise<unknown>>();

const DISCARD_ANSWER_MS = 20_000;

export async function discardComposeSession(
  draftPath: string,
  expectedRevision?: number | null,
): Promise<{ ok: boolean }> {
  const request = mxr().post("/api/v1/mail/compose/session/discard", {
    workspace: composeOwner(draftPath),
    timeoutMs: DISCARD_ANSWER_MS,
    body: { draft_path: draftPath, expected_revision: expectedRevision },
  });
  discards.add(request);
  try {
    return await request;
  } finally {
    discards.delete(request);
  }
}

export async function supportsDraftAttachmentUpload(signal?: AbortSignal): Promise<boolean> {
  const status = await mxr().get("/api/v1/admin/status", { signal });
  return status.draft_attachment_upload_supported === true;
}

interface ComposeAttachmentOwnerRequest {
  draftPath: string;
  accountId: string;
  signal?: AbortSignal;
}
interface ComposeAttachmentBeginRequest extends ComposeAttachmentOwnerRequest {
  operation: "begin";
  metadata: {
    id: string;
    draft_id: string;
    account_id: string;
    filename: string;
    mime_type: string;
    length_bytes: number;
    sha256: string;
  };
}
interface ComposeAttachmentChunkRequest extends ComposeAttachmentOwnerRequest {
  operation: "chunk";
  resourceId: string;
  offset: number;
  contentBase64: string;
}
interface ComposeAttachmentFinalizeRequest extends ComposeAttachmentOwnerRequest {
  operation: "finalize";
  resourceId: string;
  expectedRevision: number;
}
type ComposeAttachmentRequest =
  | ComposeAttachmentBeginRequest
  | ComposeAttachmentChunkRequest
  | ComposeAttachmentFinalizeRequest;
type ComposeAttachmentOwnerResponse = components["schemas"]["ComposeAttachmentOwnerResponse"];
type ComposeAttachmentChunkResponse = components["schemas"]["ComposeAttachmentChunkResponse"];

const UPLOAD_ANSWER_MS = 120_000;

export function uploadComposeAttachment(
  input: ComposeAttachmentBeginRequest,
): Promise<ComposeAttachmentOwnerResponse>;
export function uploadComposeAttachment(
  input: ComposeAttachmentChunkRequest,
): Promise<ComposeAttachmentChunkResponse>;
export function uploadComposeAttachment(
  input: ComposeAttachmentFinalizeRequest,
): Promise<ComposeAttachmentUploadResponse>;
export function uploadComposeAttachment(
  input: ComposeAttachmentRequest,
): Promise<
  ComposeAttachmentOwnerResponse | ComposeAttachmentChunkResponse | ComposeAttachmentUploadResponse
> {
  const body = {
    draft_path: input.draftPath,
    account_id: input.accountId,
    operation: input.operation,
  };
  const declaration =
    input.operation === "begin"
      ? { metadata: input.metadata }
      : input.operation === "chunk"
        ? {
            resource_id: input.resourceId,
            offset: input.offset,
            content_base64: input.contentBase64,
          }
        : {
            resource_id: input.resourceId,
            expected_revision: input.expectedRevision,
          };
  return mxr().post("/api/v1/mail/compose/session/attachment", {
    timeoutMs: UPLOAD_ANSWER_MS,
    signal: input.signal,
    workspace: composeOwner(input.draftPath),
    body: { ...body, ...declaration },
  });
}

export function fetchAccounts(): Promise<AccountsResponse> {
  return mxr().get("/api/v1/platform/accounts");
}

const composeBindings = new Map<string, WorkspaceBinding>();
export function rememberComposeBinding(path: string, binding: WorkspaceBinding): void {
  composeBindings.set(path, binding);
}
export function requireComposeBinding(path: string): WorkspaceBinding {
  const binding = composeBindings.get(path);
  if (!binding)
    throw new Error(
      "This retained editor has no workspace identity; its private text is preserved. Explicitly reopen the saved draft before continuing.",
    );
  assertWorkspaceBinding(binding);
  return binding;
}
function composeOwner(draftPath: string) {
  return ownerOf(requireComposeBinding(draftPath));
}
async function withCurrentOwner<T>(run: (binding: WorkspaceBinding) => Promise<T>): Promise<T> {
  const known = selectedWorkspace();
  if (known?.target !== getBridgeBaseUrl()) return run(await captureWorkspaceBinding());
  try {
    return await run(known);
  } catch (error) {
    if (!(error instanceof WorkspaceConflictError)) throw error;
    return run(await captureWorkspaceBinding());
  }
}
async function ownedSession(
  binding: WorkspaceBinding,
  request: (workspace: WorkspaceBinding["workspace"]) => Promise<ComposeSessionResponse>,
): Promise<ComposeSessionResponse> {
  const response = await request(ownerOf(binding));
  const next = { ...response, session: { ...response.session, binding } };
  rememberComposeBinding(next.session.draftPath, binding);
  return next;
}
