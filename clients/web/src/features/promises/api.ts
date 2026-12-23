import { mxr } from "@/api/client";
import type { components, operations } from "@/api/generated";
import { browserTimeZone } from "@/features/time/api";

type Schemas = components["schemas"];
export type PromiseDetection = Schemas["PromiseDetectionData"];
export type DetectedPromise = Schemas["DetectedPromiseData"];
export type Commitment = Schemas["CommitmentData"];

type DetectBody =
  operations["compose_session_promises"]["requestBody"]["content"]["application/json"];
type RecordBody =
  operations["mail_commitments_record"]["requestBody"]["content"]["application/json"];

export async function detectComposePromises(
  draftPath: string,
  accountId: string,
): Promise<PromiseDetection> {
  const body: DetectBody = {
    draft_path: draftPath,
    account_id: accountId,
    time_zone: browserTimeZone(),
  };
  const response = await mxr().post("/api/v1/mail/compose/session/promises", {
    body,
  });
  return response.detection;
}

export async function recordPromise(
  messageId: string,
  what: string,
  dueAt: Date,
): Promise<Commitment> {
  const body: RecordBody = {
    message_id: messageId,
    what,
    due_at: dueAt.toISOString(),
  };
  const response = await mxr().post("/api/v1/mail/commitments", { body });
  return response.commitment;
}
