const STORAGE_KEY = "mxr.compose.unsavedDraftText";
const KEPT_COPIES = 20;
export const UNSAVED_COPY_TTL_MS = 7 * 24 * 60 * 60 * 1000;

export interface UnsavedDraftFrontmatter {
  to: string;
  cc: string;
  bcc: string;
  subject: string;
  from: string;
}

export interface UnsavedDraftCopy {
  draftId: string;
  baseRevision: number | null;
  baseFingerprint: string;
  baseBody: string;
  accountId: string;
  frontmatter: UnsavedDraftFrontmatter;
  bodyMarkdown: string;
  savedAt: number;
  tabId: string;
}

export interface UnsavedDraftInput {
  draftId: string;
  baseRevision: number | null;
  baseFingerprint: string;
  baseBody: string;
  accountId: string;
  frontmatter: UnsavedDraftFrontmatter;
  bodyMarkdown: string;
  tabId?: string;
  now?: number;
}

let activeTabId = createTabId();

function createTabId(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return `tab-${Date.now()}-${Math.random().toString(36).slice(2)}`;
}

export function currentTabId(): string {
  return activeTabId;
}

export function resetTabIdForTest(tabId = createTabId()): string {
  activeTabId = tabId;
  return activeTabId;
}

export function unsavedComparableFingerprint(input: {
  frontmatter: UnsavedDraftFrontmatter;
  bodyMarkdown: string;
}): string {
  return JSON.stringify({
    to: input.frontmatter.to,
    cc: input.frontmatter.cc,
    bcc: input.frontmatter.bcc,
    subject: input.frontmatter.subject,
    from: input.frontmatter.from,
    bodyMarkdown: input.bodyMarkdown,
  });
}

function safeStorage(): Storage | null {
  if (typeof window === "undefined") return null;
  try {
    return window.localStorage ?? null;
  } catch {
    return null;
  }
}

function isFrontmatter(value: unknown): value is UnsavedDraftFrontmatter {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return false;
  const fm = value as Record<string, unknown>;
  return (
    typeof fm.to === "string" &&
    typeof fm.cc === "string" &&
    typeof fm.bcc === "string" &&
    typeof fm.subject === "string" &&
    typeof fm.from === "string"
  );
}

function isCopy(value: unknown): value is UnsavedDraftCopy {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return false;
  const item = value as Record<string, unknown>;
  return (
    typeof item.draftId === "string" &&
    item.draftId.length > 0 &&
    (item.baseRevision === null ||
      (typeof item.baseRevision === "number" && Number.isSafeInteger(item.baseRevision))) &&
    typeof item.baseFingerprint === "string" &&
    typeof item.baseBody === "string" &&
    typeof item.accountId === "string" &&
    isFrontmatter(item.frontmatter) &&
    typeof item.bodyMarkdown === "string" &&
    typeof item.savedAt === "number" &&
    Number.isFinite(item.savedAt) &&
    typeof item.tabId === "string" &&
    item.tabId.length > 0
  );
}

function isFresh(entry: UnsavedDraftCopy, now: number, ttlMs: number): boolean {
  return now - entry.savedAt <= ttlMs;
}

function readAll(now = Date.now(), ttlMs = UNSAVED_COPY_TTL_MS): UnsavedDraftCopy[] {
  const storage = safeStorage();
  if (!storage) return [];
  try {
    const raw = storage.getItem(STORAGE_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    const valid = parsed.filter(isCopy);
    const fresh = valid.filter((entry) => isFresh(entry, now, ttlMs));
    if (fresh.length !== valid.length || valid.length !== parsed.length) writeAll(fresh);
    return fresh;
  } catch {
    return [];
  }
}

function writeAll(entries: UnsavedDraftCopy[]): void {
  const storage = safeStorage();
  if (!storage) return;
  try {
    if (entries.length === 0) {
      storage.removeItem(STORAGE_KEY);
      return;
    }
    const trimmed = entries.toSorted((a, b) => a.savedAt - b.savedAt).slice(-KEPT_COPIES);
    storage.setItem(STORAGE_KEY, JSON.stringify(trimmed));
  } catch {}
}

export function keepUnsavedDraftCopy(
  input: UnsavedDraftInput,
  ttlMs = UNSAVED_COPY_TTL_MS,
): boolean {
  if (!input.draftId) return false;
  const tabId = input.tabId ?? activeTabId;
  const now = input.now ?? Date.now();
  const fingerprint = unsavedComparableFingerprint(input);
  if (fingerprint === input.baseFingerprint) {
    forgetUnsavedDraftCopy(input.draftId, tabId);
    return true;
  }
  const existing = readAll(now, ttlMs).filter(
    (entry) => !(entry.draftId === input.draftId && entry.tabId === tabId),
  );
  const next: UnsavedDraftCopy = {
    draftId: input.draftId,
    baseRevision: input.baseRevision,
    baseFingerprint: input.baseFingerprint,
    baseBody: input.baseBody,
    accountId: input.accountId,
    frontmatter: {
      to: input.frontmatter.to,
      cc: input.frontmatter.cc,
      bcc: input.frontmatter.bcc,
      subject: input.frontmatter.subject,
      from: input.frontmatter.from,
    },
    bodyMarkdown: input.bodyMarkdown,
    savedAt: now,
    tabId,
  };
  writeAll([...existing, next]);
  return true;
}

export function readUnsavedDraftCopies(
  draftId: string | undefined,
  now = Date.now(),
  ttlMs = UNSAVED_COPY_TTL_MS,
): UnsavedDraftCopy[] {
  if (!draftId) return [];
  return readAll(now, ttlMs)
    .filter((entry) => entry.draftId === draftId)
    .toSorted((a, b) => b.savedAt - a.savedAt);
}

export function forgetUnsavedDraftCopy(
  draftId: string | undefined,
  tabId = activeTabId,
  confirmedFingerprint?: string,
): void {
  if (!draftId) return;
  const entries = readAll();
  const kept = entries.filter((entry) => {
    if (entry.draftId !== draftId) return true;
    if (entry.tabId === tabId) return false;
    if (
      confirmedFingerprint !== undefined &&
      unsavedComparableFingerprint(entry) === confirmedFingerprint
    )
      return false;
    return true;
  });
  if (kept.length !== entries.length) writeAll(kept);
}

export function forgetAllUnsavedDraftCopies(draftId: string | undefined): void {
  if (!draftId) return;
  const entries = readAll();
  const kept = entries.filter((entry) => entry.draftId !== draftId);
  if (kept.length !== entries.length) writeAll(kept);
}

export function clearUnsavedDraftCopiesForAccount(accountId: string | undefined): void {
  if (!accountId) {
    clearAllUnsavedDraftCopies();
    return;
  }
  const entries = readAll();
  const kept = entries.filter((entry) => entry.accountId !== accountId);
  if (kept.length !== entries.length) writeAll(kept);
}

export function clearAllUnsavedDraftCopies(): void {
  const storage = safeStorage();
  if (!storage) return;
  try {
    storage.removeItem(STORAGE_KEY);
  } catch {}
}
