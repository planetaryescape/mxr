import { BridgeRequestError } from "@/api/client";

import {
  discardComposeSession,
  restoreComposeSession,
  startComposeSession,
  type ComposeSessionKind,
} from "../api";
import type { ComposeDraftState, ComposeIntent } from "./composeDraft";

const SENT = "draft_sent";
const GONE: ReadonlySet<string | undefined> = new Set(["draft_gone", "draft_not_found", SENT]);

export class SentElsewhereError extends Error {
  constructor() {
    super("This message was already sent. Your text is kept here.");
  }
}

function codeOf(error: unknown): string | undefined {
  return error instanceof BridgeRequestError ? error.code : undefined;
}

export function isGoneDraft(error: unknown): boolean {
  return GONE.has(codeOf(error));
}

export async function savedDraftIsGone(draft: ComposeDraftState): Promise<boolean> {
  if (!draft.draftId || draft.revision == null) return false;
  try {
    await restoreComposeSession(draft.draftId, draft.binding);
    return false;
  } catch (error) {
    return isGoneDraft(error);
  }
}

export async function replaceGoneDraft(
  draft: ComposeDraftState,
  intent: ComposeIntent,
  evenIfSent: boolean,
): Promise<ComposeDraftState> {
  if (draft.draftId && !evenIfSent) {
    try {
      const { session } = await restoreComposeSession(draft.draftId, draft.binding);
      return draft.recoverySourcePath ? draft : { ...draft, draftPath: session.draftPath };
    } catch (error) {
      if (codeOf(error) === SENT) throw new SentElsewhereError();
      if (!isGoneDraft(error)) throw error;
    }
  }
  return startAgain(draft, intent);
}

async function startAgain(
  draft: ComposeDraftState,
  intent: ComposeIntent,
): Promise<ComposeDraftState> {
  const isReply = draft.draftIntent === "reply" || draft.draftIntent === "reply_all";
  const written = isReply ? draft.draftIntent : intent.kind;
  const kind: ComposeSessionKind = intent.messageId && written ? written : "new";
  const { session } = await startComposeSession(kind, intent.messageId, intent.inviteAction);
  const found = isReply ? (session.bodyMarkdown ?? "").trim() : "";
  const hasOtherText = found !== "" && found !== draft.bodyMarkdown.trim();
  const revision = session.revision ?? null;
  return {
    ...draft,
    binding: session.binding,
    draftId: session.draftId ?? undefined,
    draftPath: session.draftPath,
    draftIntent: session.draftIntent ?? draft.draftIntent,
    revision: hasOtherText && revision !== null ? revision + 1 : revision,
    recoverySourcePath: undefined,
    preservedRecoveryPath: undefined,
    frontmatter: { ...draft.frontmatter, attach: [] },
  };
}

export async function discardDraftOrItsTrace(draft: ComposeDraftState): Promise<void> {
  try {
    await discardComposeSession(draft.draftPath, draft.revision);
  } catch (error) {
    if (!isGoneDraft(error)) throw error;
    if (!draft.draftId || draft.recoverySourcePath) return;
    await discardSavedCopy(draft.draftId, draft);
  }
}

async function discardSavedCopy(draftId: string, draft: ComposeDraftState): Promise<void> {
  try {
    const { session } = await restoreComposeSession(draftId, draft.binding);
    await discardComposeSession(session.draftPath, draft.revision);
  } catch (error) {
    if (!isGoneDraft(error)) throw error;
  }
}
