import type { MailAction, MailActionPayload } from "./pendingMailOps";

const KEY = "mxr.bulk.running";
const FORGOTTEN_AFTER_MS = 60 * 60_000;

export interface RunningBatch {
  id: string;
  action: MailAction;
  ids: string[];
  payload?: MailActionPayload;
  startedAt: number;
  work: { kind: "job" | "archive"; id: string };
}

let leaving = false;
if (typeof window !== "undefined") {
  window.addEventListener("pagehide", () => (leaving = true));
  window.addEventListener("pageshow", () => (leaving = false));
}

export function rememberBatch(batch: RunningBatch): void {
  store([...runningBatches().filter((kept) => kept.id !== batch.id), batch]);
}

export function forgetBatch(id: string): void {
  const kept = runningBatches();
  if (leaving || !kept.some((batch) => batch.id === id)) return;
  store(kept.filter((batch) => batch.id !== id));
}

export function runningBatches(): RunningBatch[] {
  try {
    const kept: unknown = JSON.parse(window.sessionStorage.getItem(KEY) ?? "[]");
    return Array.isArray(kept) ? kept.filter(isBatch) : [];
  } catch {
    return [];
  }
}

function isBatch(value: unknown): value is RunningBatch {
  if (typeof value !== "object" || value === null) return false;
  if (!("id" in value && "action" in value && "ids" in value && "work" in value)) return false;
  if (!("startedAt" in value) || typeof value.startedAt !== "number") return false;
  return Array.isArray(value.ids) && Date.now() - value.startedAt < FORGOTTEN_AFTER_MS;
}

function store(batches: RunningBatch[]): void {
  try {
    if (batches.length === 0) window.sessionStorage.removeItem(KEY);
    else window.sessionStorage.setItem(KEY, JSON.stringify(batches));
  } catch {
    return;
  }
}
