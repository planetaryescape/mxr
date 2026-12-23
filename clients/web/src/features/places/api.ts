import { mxr } from "@/api/client";
import type { components } from "@/api/generated";

type Schemas = components["schemas"];

export type SenderKind = Schemas["SenderKindData"];
export type MailKind = Schemas["MailKindData"];
export type SweepPreview = Schemas["SweepPreviewData"];
export type PlaceSwept = Extract<Schemas["ResponseData"], { kind: "PlaceSwept" }>;
export type MessageKindResponse = Extract<Schemas["ResponseData"], { kind: "MessageKind" }>;
export type SenderKindSet = Extract<Schemas["ResponseData"], { kind: "SenderKindSet" }>;
export type MessagesPinned = Extract<Schemas["ResponseData"], { kind: "MessagesPinned" }>;

export interface SweepScope {
  accountId: string;
  senderEmail: string;
}

export function previewSweep(scope: SweepScope): Promise<PlaceSwept> {
  return postSweep(scope, { dry_run: true });
}

export function commitSweep(scope: SweepScope, previewToken: string): Promise<PlaceSwept> {
  return postSweep(scope, { dry_run: false, preview_token: previewToken });
}

function postSweep(
  scope: SweepScope,
  body: { dry_run: boolean; preview_token?: string },
): Promise<PlaceSwept> {
  return mxr().post("/api/v1/mail/places/{place}/sweep", {
    params: { path: { place: "paper-trail" } },
    body: {
      account_id: scope.accountId,
      sender_email: scope.senderEmail,
      ...body,
    },
  });
}

export function pinMessages(
  messageIds: string[],
  pinned: boolean,
  expiresAt?: number,
): Promise<MessagesPinned> {
  return mxr().post("/api/v1/mail/messages/pin", {
    sendBefore: expiresAt,
    body: { message_ids: messageIds, pinned },
  });
}

export function setSenderKind(input: {
  accountId: string;
  senderEmail: string;
  kind: SenderKind | null;
  expiresAt?: number;
}): Promise<SenderKindSet> {
  return mxr().post("/api/v1/mail/senders/kind", {
    sendBefore: input.expiresAt,
    body: {
      account_id: input.accountId,
      sender_email: input.senderEmail,
      kind: input.kind,
    },
  });
}

function messageKindKey(messageId: string) {
  return ["message-kind", messageId] as const;
}

function fetchMessageKind(messageId: string): Promise<MessageKindResponse> {
  return mxr().get("/api/v1/mail/messages/{message_id}/kind", {
    params: { path: { message_id: messageId } },
  });
}

export function messageKindQuery(messageId: string) {
  return {
    queryKey: messageKindKey(messageId),
    queryFn: () => fetchMessageKind(messageId),
    staleTime: 60_000,
    retry: false,
  };
}
