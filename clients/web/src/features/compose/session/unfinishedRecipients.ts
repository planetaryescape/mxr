import type { ComposeFrontmatter } from "../api";
import { RECIPIENT_FIELDS, withFinishedAddresses, type ComposeDraftState } from "./composeDraft";

const STORAGE_KEY = "mxr.compose.unfinishedRecipients";
const KEPT_DRAFTS = 20;

type Kept = [draftId: string, typed: string[]];

function read(): Kept[] {
  try {
    const parsed: unknown = JSON.parse(window.localStorage.getItem(STORAGE_KEY) ?? "[]");
    return Array.isArray(parsed) ? parsed.filter(isKept) : [];
  } catch {
    return [];
  }
}

function isKept(entry: unknown): entry is Kept {
  return (
    Array.isArray(entry) &&
    typeof entry[0] === "string" &&
    Array.isArray(entry[1]) &&
    entry[1].length === RECIPIENT_FIELDS.length &&
    entry[1].every((text) => typeof text === "string")
  );
}

function write(kept: Kept[]): void {
  try {
    if (kept.length === 0) window.localStorage.removeItem(STORAGE_KEY);
    else window.localStorage.setItem(STORAGE_KEY, JSON.stringify(kept.slice(-KEPT_DRAFTS)));
  } catch {}
}

export function forgetUnfinished(draftId: string | undefined): void {
  const kept = read();
  const others = kept.filter(([id]) => id !== draftId);
  if (others.length < kept.length) write(others);
}

export function keepUnfinished(draftId: string | undefined, typed: ComposeFrontmatter): void {
  if (!draftId) return;
  const finished = withFinishedAddresses(typed);
  if (RECIPIENT_FIELDS.every((field) => finished[field] === typed[field])) {
    forgetUnfinished(draftId);
    return;
  }
  write([
    ...read().filter(([id]) => id !== draftId),
    [draftId, RECIPIENT_FIELDS.map((field) => typed[field])],
  ]);
}

export function unfinishedNames(draftId: string): string {
  const typed = read().find(([id]) => id === draftId)?.[1] ?? [];
  return typed
    .map((text) => text.replace(/[\s,]+$/, "").trim())
    .filter(Boolean)
    .join(", ");
}

const spaceless = (text: string) => text.replaceAll(/[\s,]+/g, " ").trim();

export function withUnfinished(draft: ComposeDraftState): ComposeDraftState {
  const typed = read().find(([id]) => id === draft.draftId)?.[1];
  if (!typed) return draft;
  const frontmatter = { ...draft.frontmatter };
  for (const [at, field] of RECIPIENT_FIELDS.entries()) frontmatter[field] = typed[at] ?? "";
  const finished = withFinishedAddresses(frontmatter);
  const same = RECIPIENT_FIELDS.every(
    (field) => spaceless(finished[field]) === spaceless(draft.frontmatter[field]),
  );
  return same ? { ...draft, frontmatter } : draft;
}
