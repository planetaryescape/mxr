const EMAIL = /^[^\s@:/]+@[^\s@:/]+\.[^\s@:/]+$/;
const SENT_SCHEMES = new Set(["http:", "https:", "mailto:", "tel:"]);

export function linkAddress(written: string): string | null {
  const text = written.trim();
  if (!text || /\s/.test(text)) return null;
  if (EMAIL.test(text)) return `mailto:${text}`;
  const hasScheme = /^[a-z][a-z\d+.-]*:(?!\d+(?:[/?#]|$))/i.test(text);
  const href = hasScheme ? text : `https://${text}`;
  if (!URL.canParse(href)) return null;
  const { protocol, hostname } = new URL(href);
  if (!SENT_SCHEMES.has(protocol)) return null;
  if (!hasScheme && !hostname.includes(".") && hostname !== "localhost") return null;
  return href;
}
