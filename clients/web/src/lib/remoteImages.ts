export function isRemoteSrc(src: string): boolean {
  const value = src.trim();
  return value !== "" && !/^(data|blob|cid):/i.test(value);
}

export function remoteHost(src: string): string | null {
  return parseRemote(src)?.hostname ?? null;
}

const RELATIVE_BASE = "relative.invalid";

function parseRemote(src: string): URL | null {
  if (!isRemoteSrc(src)) return null;
  try {
    const url = new URL(src.trim(), `https://${RELATIVE_BASE}`);
    return url.hostname === RELATIVE_BASE ? null : url;
  } catch {
    return null;
  }
}

export function isTrackerImage(node: Element): boolean {
  return isTinyImage(node) || isKnownTrackerSrc(node.getAttribute("src") ?? "");
}

function isTinyImage(node: Element): boolean {
  const width = numericAttr(node, "width");
  const height = numericAttr(node, "height");
  return (width !== undefined && width <= 2) || (height !== undefined && height <= 2);
}

function isKnownTrackerSrc(src: string): boolean {
  const url = parseRemote(src);
  if (!url) return false;
  const host = url.hostname.toLowerCase();
  const path = url.pathname.toLowerCase();
  return (
    host === "mailtrack.io" ||
    host === "track.customer.io" ||
    host.startsWith("email.mg.") ||
    (host === "sendgrid.net" && path.startsWith("/wf/open")) ||
    (host === "mandrillapp.com" && path.startsWith("/track"))
  );
}

function numericAttr(node: Element, attr: string): number | undefined {
  const value = node.getAttribute(attr);
  if (!value) return undefined;
  const parsed = Number.parseInt(value, 10);
  return Number.isFinite(parsed) ? parsed : undefined;
}
