interface FirstRead {
  token: string;
  at: number;
  answer: Promise<Response>;
}

declare global {
  interface Window {
    mxrFirstReads?: Map<string, FirstRead>;
  }
}

const KEPT_MS = 10_000;

function takeFirstRead(url: string, init: RequestInit | undefined): Promise<Response> | undefined {
  const read = window.mxrFirstReads?.get(url);
  if (!read || (init?.method ?? "GET") !== "GET") return undefined;
  window.mxrFirstReads?.delete(url);
  const token = new Headers(init?.headers).get("authorization");
  const fresh = performance.now() - read.at < KEPT_MS;
  return fresh && token === `Bearer ${read.token}` ? read.answer : undefined;
}

export function endFirstReads(): boolean {
  const asked = window.mxrFirstReads !== undefined;
  delete window.mxrFirstReads;
  return asked;
}

export const fetchWithFirstReads: typeof globalThis.fetch = async (input, init) => {
  const early = typeof input === "string" ? takeFirstRead(input, init) : undefined;
  const response = await early?.catch(() => undefined);
  init?.signal?.throwIfAborted();
  return response?.ok ? response : globalThis.fetch(input, init);
};
