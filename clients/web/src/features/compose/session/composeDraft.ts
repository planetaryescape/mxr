import type {
  ComposeFrontmatter,
  ComposeDraftIntent,
  ComposeIssue,
  ComposeSession,
  ComposeSessionKind,
  InviteReplyAction,
} from "../api";

import type { WorkspaceBinding } from "@/lib/workspaceOwner";
import type { ModelSpan } from "../assist/modelSpans";

export interface ComposeDraftState {
  binding?: WorkspaceBinding;
  draftId?: string;
  revision?: number | null;
  draftPath: string;
  recoverySourcePath?: string;
  preservedRecoveryPath?: string;
  rawContent: string;
  frontmatter: ComposeFrontmatter;
  bodyMarkdown: string;
  modelSpans?: readonly ModelSpan[];
  issues: ComposeIssue[];
  accountId: string;
  kind: string;
  draftIntent?: ComposeDraftIntent;
  editorCommand?: string;
  cursorLine?: number;
}

export interface ComposeIntent {
  key: string;
  title: string;
  kind: ComposeSessionKind;
  messageId?: string;
  contextThreadId?: string;
  contextTitle?: string;
  inviteAction?: InviteReplyAction;
  draftId?: string;
  prefillTo?: string;
  prefillSubject?: string;
  prefillBody?: string;
  openAssist?: boolean;
  opensItself?: boolean;
  quiet?: boolean;
  staysOnEscape?: boolean;
}

export interface ComposeSaveSnapshot {
  binding?: WorkspaceBinding;
  draftId?: string;
  revision?: number | null;
  draftPath: string;
  recoverySourcePath?: string;
  accountId: string;
  fingerprint: string;
  frontmatter: ComposeFrontmatter;
  body: string;
}

export interface Snippet {
  name: string;
  body: string;
}

export function applyPrefill(
  draft: ComposeDraftState,
  intent: ComposeIntent,
): { draft: ComposeDraftState; changed: boolean } {
  let changed = false;
  const body = intent.prefillBody?.trim();
  if (body && !draft.bodyMarkdown.includes(body)) {
    const rest = draft.bodyMarkdown.trim();
    draft = { ...draft, bodyMarkdown: rest ? `${body}\n\n${rest}` : body };
    changed = true;
  }
  if (intent.kind !== "new") return { draft, changed };
  const to = intent.prefillTo?.trim();
  const subject = intent.prefillSubject?.trim();
  const frontmatter = { ...draft.frontmatter };
  if (to && !frontmatter.to.trim()) {
    frontmatter.to = to;
    changed = true;
  }
  if (subject && !frontmatter.subject.trim()) {
    frontmatter.subject = subject;
    changed = true;
  }
  return { draft: { ...draft, frontmatter }, changed };
}

const FIRST_REVISION = 1;

export const OTHER_TEXT_SAVED = "The saved draft has other text. Your text here is kept.";

export function isUntouchedReply(intent: ComposeIntent, draft: ComposeDraftState): boolean {
  return (
    (intent.kind === "reply" || intent.kind === "reply_all") &&
    !intent.draftId &&
    draft.revision === FIRST_REVISION &&
    draft.bodyMarkdown.trim() === "" &&
    draft.frontmatter.attach.length === 0
  );
}

export function draftFromSession(
  session: ComposeSession,
  fallbackAccountId = "",
): ComposeDraftState {
  return {
    binding: session.binding,
    draftId: session.draftId ?? undefined,
    revision: session.revision,
    draftPath: session.draftPath,
    recoverySourcePath: session.recoverySourcePath ?? undefined,
    rawContent: session.rawContent,
    frontmatter: {
      to: session.frontmatter.to ?? "",
      cc: session.frontmatter.cc ?? "",
      bcc: session.frontmatter.bcc ?? "",
      subject: session.frontmatter.subject ?? "",
      from: session.frontmatter.from ?? "",
      attach: session.frontmatter.attach ?? [],
    },
    bodyMarkdown: session.bodyMarkdown ?? "",
    issues: session.issues ?? [],
    accountId: session.accountId ?? fallbackAccountId,
    kind: session.kind ?? "new",
    draftIntent: session.draftIntent ?? undefined,
    editorCommand: session.editorCommand ?? undefined,
    cursorLine: session.cursorLine ?? undefined,
  };
}

export function captureSaveSnapshot(draft: ComposeDraftState): ComposeSaveSnapshot {
  return {
    binding: draft.binding,
    draftId: draft.draftId,
    revision: draft.revision,
    draftPath: draft.draftPath,
    recoverySourcePath: draft.recoverySourcePath,
    accountId: draft.accountId,
    fingerprint: draftFingerprint(draft),
    frontmatter: { ...draft.frontmatter, attach: [...draft.frontmatter.attach] },
    body: draft.bodyMarkdown,
  };
}

export function composeQueueKey(draftPath: string, recoverySourcePath?: string): string {
  return `compose:${recoverySourcePath ?? draftPath}`;
}

export function draftFingerprint(draft: ComposeDraftState): string {
  return JSON.stringify({
    accountId: draft.accountId,
    to: draft.frontmatter.to,
    cc: draft.frontmatter.cc,
    bcc: draft.frontmatter.bcc,
    subject: draft.frontmatter.subject,
    from: draft.frontmatter.from,
    attach: draft.frontmatter.attach,
    body: draft.bodyMarkdown,
  });
}

const FINISHED_ADDRESS = /^[^\s@<>",;]+@[^\s@<>",;]+$/;

function isFinishedAddress(entry: string): boolean {
  const named = entry.match(/^(.*)<([^<>]*)>$/);
  if (!named) return FINISHED_ADDRESS.test(entry);
  const quotes = named[1]?.replace(/\\./g, "").split('"').length ?? 1;
  return quotes % 2 === 1 && FINISHED_ADDRESS.test((named[2] ?? "").trim());
}

export const RECIPIENT_FIELDS = ["to", "cc", "bcc"] as const;

type Recipients = Pick<ComposeFrontmatter, (typeof RECIPIENT_FIELDS)[number]>;

export function allRecipients(frontmatter: Recipients): string[] {
  return RECIPIENT_FIELDS.flatMap((field) => splitAddresses(frontmatter[field]));
}

export function unfinishedAddressIssues({
  frontmatter,
}: Pick<ComposeDraftState, "frontmatter">): ComposeIssue[] {
  return allRecipients(frontmatter)
    .filter((entry) => !isFinishedAddress(entry))
    .map((entry) => ({
      severity: "error",
      message: entry.includes("@")
        ? `“${entry}” is not a whole email address`
        : `“${entry}” has no email address`,
    }));
}

export function withFinishedAddresses(frontmatter: ComposeFrontmatter): ComposeFrontmatter {
  const next = { ...frontmatter };
  for (const field of RECIPIENT_FIELDS) {
    const entries = splitAddresses(frontmatter[field]);
    if (!entries.every(isFinishedAddress))
      next[field] = entries.filter(isFinishedAddress).join(", ");
  }
  return next;
}

export function keepTyped(saved: ComposeDraftState, typed: ComposeDraftState): ComposeDraftState {
  return {
    ...saved,
    bodyMarkdown: typed.bodyMarkdown,
    modelSpans: typed.modelSpans,
    frontmatter: { ...typed.frontmatter, attach: saved.frontmatter.attach },
  };
}

export function localComposeIssues(draft: ComposeDraftState): ComposeIssue[] {
  const issues: ComposeIssue[] = [];
  if (!draft.frontmatter.to.trim())
    issues.push({ severity: "error", message: "Add at least one recipient" });
  issues.push(...unfinishedAddressIssues(draft));
  if (!draft.frontmatter.subject.trim())
    issues.push({ severity: "warning", message: "Subject is empty" });
  if (!draft.bodyMarkdown.trim())
    issues.push({ severity: "warning", message: "Message body is empty" });
  return issues;
}

export function splitAddresses(value: string): string[] {
  const entries: string[] = [];
  let start = 0;
  let quoted = false;
  let comments = 0;
  for (let at = 0; at < value.length; at += 1) {
    const char = value[at];
    if (char === "\\") at += 1;
    else if (char === '"' && comments === 0) quoted = !quoted;
    else if (quoted) continue;
    else if (char === "(") comments += 1;
    else if (char === ")") comments -= 1;
    else if (char === "," && comments === 0) {
      entries.push(value.slice(start, at));
      start = at + 1;
    }
  }
  const whole = quoted || comments !== 0 ? value.split(",") : [...entries, value.slice(start)];
  return whole.map((entry) => entry.trim()).filter(Boolean);
}

export function plainName(name: string): string {
  const quoted = name.trim().match(/^"(.*)"$/);
  return quoted ? (quoted[1] ?? "").replace(/\\(.)/g, "$1") : name.trim();
}

export function addressList(value: string): { name: string | null; email: string }[] {
  return splitAddresses(value).map((entry) => {
    const match = entry.match(/^(.*?)\s*<([^>]+)>$/);
    if (!match) return { name: null, email: entry };
    const name = plainName(match[1] ?? "");
    return { name: name || null, email: (match[2] ?? "").trim() };
  });
}

export function firstAddress(value: string): string | undefined {
  const first = splitAddresses(value)[0];
  if (!first) return undefined;
  const match = first.match(/<([^>]+)>/);
  return (match?.[1] ?? first).trim() || undefined;
}

export function countRecipients(frontmatter: ComposeFrontmatter): number {
  return allRecipients(frontmatter).length;
}

export function expandSnippet(value: string, snippets: Snippet[]): string {
  const match = value.match(/(^|\s);([A-Za-z0-9_-]+) $/);
  if (!match) return value;
  const snippet = snippets.find((item) => item.name === match[2]);
  if (!snippet) return value;
  return `${value.slice(0, match.index)}${match[1] ?? ""}${snippet.body}`;
}

export function asSentence(text: string): string {
  return /[.!?]$/.test(text.trimEnd()) ? text.trimEnd() : `${text.trimEnd()}.`;
}

export function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
