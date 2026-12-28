import { toast } from "sonner";

export const NOT_SENT_TOAST_PREFIX = "not-sent-";

interface ShownNotSent {
  id: string;
  title: string;
  description: string;
  onRetry?: () => void;
  kind: "error" | "warning";
}

const shown = new Map<string, ShownNotSent>();
const pending = new Set<string>();

export function isNotSentToastId(id: string | number | undefined): boolean {
  return typeof id === "string" && id.startsWith(NOT_SENT_TOAST_PREFIX);
}

export function isNotSentPending(letter: string): boolean {
  return pending.has(letter);
}

export function notSentToast(letter: string): string {
  forgetNotSent(letter);
  const id = `${NOT_SENT_TOAST_PREFIX}${crypto.randomUUID()}`;
  shown.set(letter, { id, title: "", description: "", kind: "warning" });
  return id;
}

function renderNotSent(letter: string, entry: ShownNotSent): void {
  const isLocked = pending.has(letter);
  const action = entry.onRetry
    ? {
        label: "Retry",
        onClick: () => {
          if (pending.has(letter)) return;
          entry.onRetry?.();
        },
        ...(isLocked
          ? { actionButtonStyle: { pointerEvents: "none" as const, opacity: 0.5 } }
          : {}),
      }
    : undefined;
  const options = {
    id: entry.id,
    duration: Infinity,
    description: entry.description,
    ...(action ? { action } : {}),
  };
  if (entry.kind === "error") toast.error(entry.title, options);
  else toast.warning(entry.title, options);
}

export function showNotSentError(
  letter: string,
  title: string,
  description: string,
  onRetry?: () => void,
): string {
  const id = notSentToast(letter);
  const entry: ShownNotSent = { id, title, description, onRetry, kind: "error" };
  shown.set(letter, entry);
  renderNotSent(letter, entry);
  return id;
}

export function setNotSentPending(letter: string | undefined, locked: boolean): void {
  if (!letter) return;
  if (locked) pending.add(letter);
  else pending.delete(letter);
  const entry = shown.get(letter);
  if (entry && entry.title) renderNotSent(letter, entry);
}

export function forgetNotSent(letter: string | undefined): void {
  if (!letter) return;
  pending.delete(letter);
  const entry = shown.get(letter);
  if (!entry) return;
  shown.delete(letter);
  toast.dismiss(entry.id);
}
