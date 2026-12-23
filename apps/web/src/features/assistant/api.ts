import { mxr } from "@/api/client";
import type { components } from "@/api/generated";

type Schemas = components["schemas"];
export type AssistantAvailability = Schemas["AssistantAvailabilityData"];
export type AssistantModels = Schemas["AssistantModelsData"];
export type AssistantModelChoice = Schemas["ModelChoiceData"];
export type AssistantConversation = Schemas["AssistantConversationData"];
export type AssistantSummary = Schemas["AssistantConversationSummaryData"];
export type AssistantItem = Schemas["AssistantItemData"];
export type AssistantPending = Schemas["AssistantPendingData"];
export type AssistantQuestion = Schemas["AssistantQuestionData"];
export type AssistantDecision = Schemas["AssistantDecisionData"];
export type AssistantAnswer = Schemas["AssistantAnswerData"];
export type AssistantProgress = Schemas["AssistantProgressData"];
export type AssistantViewContext = Schemas["AssistantViewContextData"];
export type AssistantCallState = Schemas["AssistantCallStateData"];
export type AssistantDelete = Schemas["AssistantDeleteData"];
export type AssistantStepRows = {
  rows: Schemas["AssistantReadoutRowData"][];
  listed: number;
  total?: number | null;
};

export const assistantKeys = {
  all: ["assistant"] as const,
  availability: ["assistant", "availability"] as const,
  models: ["assistant", "models"] as const,
  list: ["assistant", "conversations"] as const,
  conversation: (id: string) => ["assistant", "conversation", id] as const,
};

export async function fetchAvailability(): Promise<AssistantAvailability> {
  return (await mxr().get("/api/v1/mail/assistant/availability")).availability;
}

export async function fetchModels(): Promise<AssistantModels> {
  return (await mxr().get("/api/v1/mail/assistant/models")).models;
}

export async function setModel(model: string): Promise<AssistantModels> {
  return (await mxr().post("/api/v1/mail/assistant/model", { body: { model } })).change.models;
}

export async function fetchConversations(): Promise<AssistantSummary[]> {
  const response = await mxr().get("/api/v1/mail/assistant/conversations", {
    params: { query: { limit: 50 } },
  });
  return response.conversations;
}

export async function fetchConversation(id: string): Promise<AssistantConversation> {
  const response = await mxr().get("/api/v1/mail/assistant/conversations/{id}", {
    params: { path: { id } },
  });
  return response.conversation;
}

export async function fetchStepRows(
  conversationId: string,
  callId: string,
  seq: number,
): Promise<AssistantStepRows> {
  return mxr().get("/api/v1/mail/assistant/conversations/{id}/steps/{call_id}/rows", {
    params: { path: { id: conversationId, call_id: callId }, query: { seq } },
  });
}

export async function sendMessage(input: {
  conversationId: string | null;
  message: string;
  context: AssistantViewContext;
}): Promise<AssistantConversation> {
  const response = await mxr().post("/api/v1/mail/assistant/conversations", {
    body: {
      conversation_id: input.conversationId ?? undefined,
      message: input.message,
      context: input.context,
    },
  });
  return response.conversation;
}

export async function decide(
  conversationId: string,
  decisions: AssistantDecision[],
): Promise<AssistantConversation> {
  const response = await mxr().post("/api/v1/mail/assistant/conversations/{id}/decide", {
    params: { path: { id: conversationId } },
    body: { decisions },
  });
  return response.conversation;
}

export async function cancelTurn(conversationId: string): Promise<AssistantConversation> {
  const response = await mxr().post("/api/v1/mail/assistant/conversations/{id}/cancel", {
    params: { path: { id: conversationId } },
  });
  return response.conversation;
}

export async function setAutoApprove(
  conversationId: string,
  enabled: boolean,
): Promise<AssistantConversation> {
  const response = await mxr().post("/api/v1/mail/assistant/conversations/{id}/auto-approve", {
    params: { path: { id: conversationId } },
    body: { enabled },
  });
  return response.conversation;
}

export async function deleteConversation(
  conversationId: string,
  { dryRun = false }: { dryRun?: boolean } = {},
): Promise<AssistantDelete> {
  const response = await mxr().post("/api/v1/mail/assistant/conversations/{id}/delete", {
    params: { path: { id: conversationId } },
    body: { dry_run: dryRun },
  });
  return response.delete;
}
