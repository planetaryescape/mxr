import { toast } from "sonner";

const shown = new Map<string, string>();

export function notSentToast(letter: string): string {
  forgetNotSent(letter);
  const id = `not-sent-${crypto.randomUUID()}`;
  shown.set(letter, id);
  return id;
}

export function forgetNotSent(letter: string) {
  const id = shown.get(letter);
  if (!id) return;
  shown.delete(letter);
  toast.dismiss(id);
}
