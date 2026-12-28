const KEY = "mxr.undo";

export type KeptUndo =
  | { kind: "mutation"; ids: string[]; expiresAt: number }
  | {
      kind: "snooze";
      ids: string[];
      before: [string, string][];
      wakeTimesLost?: boolean;
      expiresAt: number;
    }
  | { kind: "pending"; action: string; startedAt: number; expiresAt: number; ids: string[] };

export function rememberUndo(ids: readonly string[], expiresAt: number): void {
  if (ids.length === 0) {
    forgetUndo();
    return;
  }
  save(JSON.stringify({ kind: "mutation", ids: [...ids], expiresAt }));
}

export function rememberSnoozeUndo(
  ids: readonly string[],
  before: ReadonlyMap<string, string>,
  expiresAt: number,
  wakeTimesLost = false,
): void {
  if (ids.length === 0) {
    forgetUndo();
    return;
  }
  save(
    JSON.stringify({
      kind: "snooze",
      ids: [...ids],
      before: [...before.entries()],
      wakeTimesLost,
      expiresAt,
    }),
  );
}

export function rememberPendingUndo(action: string, startedAt: number, expiresAt: number): void {
  save(JSON.stringify({ kind: "pending", action, startedAt, expiresAt }));
}

export function forgetUndo(): void {
  try {
    window.sessionStorage.removeItem(KEY);
  } catch {
    return;
  }
}

export function recallUndo(now = Date.now()): KeptUndo | null {
  const raw = stored();
  if (!raw) return null;
  if (raw.startsWith("{")) {
    try {
      const parsed: unknown = JSON.parse(raw);
      if (!isObject(parsed) || typeof parsed.expiresAt !== "number" || parsed.expiresAt <= now) {
        return null;
      }
      if (parsed.kind === "mutation" && isStringArray(parsed.ids) && parsed.ids.length > 0) {
        return { kind: "mutation", ids: parsed.ids, expiresAt: parsed.expiresAt };
      }
      if (parsed.kind === "snooze" && isStringArray(parsed.ids) && parsed.ids.length > 0) {
        const before = Array.isArray(parsed.before)
          ? parsed.before.filter(
              (entry): entry is [string, string] =>
                Array.isArray(entry) &&
                entry.length === 2 &&
                typeof entry[0] === "string" &&
                typeof entry[1] === "string",
            )
          : [];
        return {
          kind: "snooze",
          ids: parsed.ids,
          before,
          wakeTimesLost: parsed.wakeTimesLost === true,
          expiresAt: parsed.expiresAt,
        };
      }
      if (
        parsed.kind === "pending" &&
        typeof parsed.action === "string" &&
        typeof parsed.startedAt === "number"
      ) {
        return {
          kind: "pending",
          action: parsed.action,
          startedAt: parsed.startedAt,
          expiresAt: parsed.expiresAt,
          ids: [],
        };
      }
    } catch {
      return null;
    }
    return null;
  }
  const [until, ...ids] = raw.split(" ");
  const expiresAt = Number(until);
  return ids.length > 0 && expiresAt > now ? { kind: "mutation", ids, expiresAt } : null;
}

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function isStringArray(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((entry) => typeof entry === "string");
}

function save(value: string): void {
  try {
    window.sessionStorage.setItem(KEY, value);
  } catch {
    return;
  }
}

function stored(): string {
  try {
    return window.sessionStorage.getItem(KEY) ?? "";
  } catch {
    return "";
  }
}
