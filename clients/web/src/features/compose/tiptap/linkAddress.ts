const EMAIL = /^[^\s@:/]+@[^\s@:/]+\.[^\s@:/]+$/;
const SENT_SCHEMES = new Set(["http:", "https:", "mailto:", "tel:"]);
const LOCAL_HOST = /^(?:localhost|127\.0\.0\.1|\[::1\])(?::\d+)?(?:[/?#]|$)/i;

export function linkAddress(written: string): string | null {
  const text = written.trim();
  if (!text || /\s/.test(text)) return null;
  if (EMAIL.test(text)) return `mailto:${text}`;
  const hasScheme = /^[a-z][a-z\d+.-]*:(?!\d+(?:[/?#]|$))/i.test(text);
  const defaultScheme = LOCAL_HOST.test(text) ? "http" : "https";
  const href = hasScheme ? text : `${defaultScheme}://${text}`;
  if (!URL.canParse(href)) return null;
  const { protocol, hostname } = new URL(href);
  if (!SENT_SCHEMES.has(protocol)) return null;
  if (!hasScheme && !hostname.includes(".") && hostname !== "localhost") return null;
  return href;
}
