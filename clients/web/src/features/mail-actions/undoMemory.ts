const KEY = "mxr.undo";

export interface KeptUndo {
  ids: string[];
  expiresAt: number;
}

export function rememberUndo(ids: readonly string[], expiresAt: number): void {
  if (ids.length === 0) {
    forgetUndo();
    return;
  }
  try {
    window.sessionStorage.setItem(KEY, [expiresAt, ...ids].join(" "));
  } catch {
    return;
  }
}

export function forgetUndo(): void {
  try {
    window.sessionStorage.removeItem(KEY);
  } catch {
    return;
  }
}

export function recallUndo(now = Date.now()): KeptUndo | null {
  const [until, ...ids] = stored().split(" ");
  const expiresAt = Number(until);
  return ids.length > 0 && expiresAt > now ? { ids, expiresAt } : null;
}

function stored(): string {
  try {
    return window.sessionStorage.getItem(KEY) ?? "";
  } catch {
    return "";
  }
}
