import DOMPurify from "dompurify";

export const BLOCKED_IMAGE_CLASS = "mxr-image-blocked";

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

interface SanitizeOpts {
  allowRemoteImages?: boolean;
  inline?: boolean;
  stripLightBackgrounds?: boolean;
  stripDarkTextColors?: boolean;
}

export type EmailHtmlCanvas = "dark" | "paper" | "original";
export type EmailHtmlPreference = "auto" | "dark" | "original";

export interface PreparedEmailHtml {
  html: string;
  canvas: EmailHtmlCanvas;
  designed: boolean;
}

interface SanitizedEmailHtml {
  html: string;
  designed: boolean;
}

export function sanitizeHtml(html: string, opts: SanitizeOpts = {}): string {
  return sanitizeHtmlWithDesign(html, opts).html;
}

export function sanitizeReaderHtml(html: string, opts: { allowRemoteImages: boolean }): string {
  return sanitizeHtmlWithDesign(html, { allowRemoteImages: opts.allowRemoteImages, inline: true })
    .html;
}

export function prepareEmailHtml(
  html: string,
  options: { allowRemoteImages: boolean; preference: EmailHtmlPreference; darkScheme: boolean },
): PreparedEmailHtml {
  const sanitized = sanitizeHtmlWithDesign(html, { allowRemoteImages: options.allowRemoteImages });
  const canvas: EmailHtmlCanvas =
    options.preference === "original"
      ? "original"
      : options.preference === "dark"
        ? "dark"
        : !options.darkScheme
          ? "original"
          : sanitized.designed
            ? "paper"
            : "dark";
  return { html: styleForCanvas(sanitized.html, canvas), canvas, designed: sanitized.designed };
}

function sanitizeHtmlWithDesign(html: string, opts: SanitizeOpts = {}): SanitizedEmailHtml {
  const dom = DOMPurify(window);
  let designed = false;
  const beforeSanitizeAttributes = (node: Element) => {
    designed ||= node instanceof window.Element && node.hasAttribute("bgcolor");
  };
  const hook = (node: Element) => {
    if (node.tagName === "A") {
      node.setAttribute("rel", "noopener noreferrer");
      node.setAttribute("target", "_blank");
      if (!isWebOrMailHref(node.getAttribute("href") ?? "")) {
        node.removeAttribute("href");
      }
    }
    if (
      opts.inline &&
      node.tagName === "IMG" &&
      !isWebOrInlineImageSrc(node.getAttribute("src") ?? "")
    ) {
      node.remove();
      return;
    }
    if (node.hasAttribute("style")) {
      const style = sanitizeInlineStyle(node.getAttribute("style") ?? "", opts);
      if (style) {
        node.setAttribute("style", style);
      } else {
        node.removeAttribute("style");
      }
    }
    designed ||= hasDesignSignal(node);
    if (node.tagName === "IMG" && isTrackerImage(node)) {
      node.remove();
      return;
    }
    if (
      node.tagName === "IMG" &&
      opts.allowRemoteImages === false &&
      isRemoteSrc(node.getAttribute("src") ?? "")
    ) {
      const note = node.ownerDocument.createElement("span");
      note.className = BLOCKED_IMAGE_CLASS;
      note.textContent = "Image blocked";
      const alt = node.getAttribute("alt")?.trim();
      if (alt) note.setAttribute("title", alt);
      node.replaceWith(note);
    }
  };
  const keepBlockedNoteClass = (
    _node: Element,
    data: { attrName: string; attrValue: string; forceKeepAttr?: boolean },
  ) => {
    if (opts.inline && data.attrName === "class" && data.attrValue === BLOCKED_IMAGE_CLASS) {
      data.forceKeepAttr = true;
    }
  };
  dom.addHook("beforeSanitizeAttributes", beforeSanitizeAttributes);
  dom.addHook("afterSanitizeAttributes", hook);
  dom.addHook("uponSanitizeAttribute", keepBlockedNoteClass);
  let clean: string;
  try {
    const sanitized = dom.sanitize(html, {
      ALLOWED_TAGS: [
        "a",
        "abbr",
        "address",
        "article",
        "aside",
        "b",
        "blockquote",
        "br",
        "caption",
        "cite",
        "code",
        "col",
        "colgroup",
        "dd",
        "del",
        "details",
        "dfn",
        "div",
        "dl",
        "dt",
        "em",
        "figcaption",
        "figure",
        "footer",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "header",
        "hr",
        "i",
        "img",
        "ins",
        "kbd",
        "li",
        "main",
        "mark",
        "nav",
        "ol",
        "p",
        "pre",
        "q",
        "s",
        "samp",
        "section",
        "small",
        "span",
        "strong",
        "sub",
        "summary",
        "sup",
        "table",
        "tbody",
        "td",
        "tfoot",
        "th",
        "thead",
        "time",
        "tr",
        "u",
        "ul",
        "var",
        "wbr",
      ],
      ALLOWED_ATTR: opts.inline ? INLINE_ATTRS : FRAME_ATTRS,
      ALLOW_DATA_ATTR: false,
      FORBID_TAGS: ["script", "style", "iframe", "object", "embed", "base", "link", "meta", "form"],
      FORBID_ATTR: ["onerror", "onload", "onclick", "onmouseover", "onfocus", "onblur"],
      ADD_URI_SAFE_ATTR: ["target"],
    });
    // SAFETY: DOMPurify receives a string and returns serialized markup unless Trusted Types are requested.
    clean = sanitized as string;
  } finally {
    dom.removeHook("beforeSanitizeAttributes");
    dom.removeHook("afterSanitizeAttributes");
    dom.removeHook("uponSanitizeAttribute");
  }
  return { html: clean, designed };
}

const INLINE_ATTRS = [
  "href",
  "title",
  "alt",
  "src",
  "width",
  "height",
  "colspan",
  "rowspan",
  "scope",
  "datetime",
  "cite",
  "lang",
  "dir",
];

const FRAME_ATTRS = [...INLINE_ATTRS, "rel", "target", "name", "id", "class", "style"];

function isWebOrMailHref(href: string): boolean {
  return /^(https?:|mailto:)/i.test(href.trim());
}

function isWebOrInlineImageSrc(src: string): boolean {
  return /^(https?:\/\/|data:image\/)/i.test(src.trim());
}

function hasDesignSignal(node: Element): boolean {
  if (node.tagName === "TABLE") {
    const width = Number.parseInt(node.getAttribute("width") ?? "", 10);
    if (Number.isFinite(width) && width >= 500 && width <= 700) return true;
  }
  if (node.tagName === "IMG") {
    const width = Number.parseInt(node.getAttribute("width") ?? "", 10);
    const height = Number.parseInt(node.getAttribute("height") ?? "", 10);
    if ((Number.isFinite(width) && width >= 480) || (Number.isFinite(height) && height >= 240)) {
      return true;
    }
  }
  if (node.hasAttribute("bgcolor")) return true;
  const style = node.getAttribute("style") ?? "";
  const colorDeclaration = style
    .split(";")
    .map((part) => part.trim())
    .find((part) => /^color\s*:/i.test(part));
  const color = colorDeclaration
    ?.slice(colorDeclaration.indexOf(":") + 1)
    .replace(/!important/gi, "")
    .trim();
  if (color) {
    const rgb = readBrowserColor(color)?.rgb;
    if (!rgb || !isNeutralColor(rgb)) return true;
  }
  const background = readInlineBackground(node);
  return background !== null && !isTransparent(background);
}

function isNeutralColor(rgb: [number, number, number]): boolean {
  return Math.max(...rgb) - Math.min(...rgb) <= 12;
}

function readInlineBackground(node: Element): string | null {
  const style = node.getAttribute("style");
  if (!style) return null;
  const declaration = style
    .split(";")
    .map((part) => part.trim())
    .find((part) => /^(background|background-color)\s*:/i.test(part));
  if (!declaration) return null;
  return declaration
    .slice(declaration.indexOf(":") + 1)
    .replace(/!important/gi, "")
    .trim();
}

function styleForCanvas(html: string, canvas: EmailHtmlCanvas): string {
  if (canvas === "original") return html;
  const document = new DOMParser().parseFromString(html, "text/html");
  for (const element of document.body.querySelectorAll<HTMLElement>("[style], [bgcolor]")) {
    let warmedBackground = false;
    if (canvas === "dark") {
      element.removeAttribute("bgcolor");
      element.style.removeProperty("color");
      element.style.removeProperty("background");
      element.style.removeProperty("background-color");
      if (!element.getAttribute("style")?.trim()) element.removeAttribute("style");
      continue;
    }
    if (element.hasAttribute("bgcolor")) {
      const background = element.getAttribute("bgcolor") ?? "";
      if (isLightNeutralBackground(background)) {
        if (canvas === "paper") {
          element.setAttribute("bgcolor", "#f1eee9");
          warmedBackground = true;
        } else element.removeAttribute("bgcolor");
      }
    }
    const style = element.style;
    if (style.backgroundColor && isLightNeutralBackground(style.backgroundColor)) {
      if (canvas === "paper") {
        style.backgroundColor = "#f1eee9";
        warmedBackground = true;
      } else style.removeProperty("background-color");
    }
    if (style.background && isLightNeutralBackground(style.backgroundColor || "")) {
      if (canvas === "paper") {
        style.background = "#f1eee9";
        warmedBackground = true;
      } else style.removeProperty("background");
    }
    const appliedBackground = style.backgroundColor || element.getAttribute("bgcolor");
    if (canvas === "paper" && warmedBackground && style.color && appliedBackground) {
      const readableColor = readableNeutralForeground(style.color, appliedBackground);
      if (readableColor) style.color = readableColor;
    }
  }
  return document.body.innerHTML;
}

function isTransparent(value: string): boolean {
  const normalized = value.trim().toLowerCase();
  if (normalized === "transparent" || normalized === "none") return true;
  return readBrowserColor(normalized)?.alpha === 0;
}

const allowedStyleProperties = new Set([
  "background",
  "background-color",
  "border",
  "border-bottom",
  "border-collapse",
  "border-left",
  "border-radius",
  "border-right",
  "border-top",
  "color",
  "display",
  "font-family",
  "font-size",
  "font-style",
  "font-weight",
  "height",
  "letter-spacing",
  "line-height",
  "margin",
  "margin-bottom",
  "margin-left",
  "margin-right",
  "margin-top",
  "max-width",
  "min-width",
  "padding",
  "padding-bottom",
  "padding-left",
  "padding-right",
  "padding-top",
  "text-align",
  "text-decoration",
  "text-transform",
  "vertical-align",
  "white-space",
  "width",
]);

function sanitizeInlineStyle(style: string, opts: SanitizeOpts = {}): string {
  return style
    .split(";")
    .map((declaration) => declaration.trim())
    .filter(Boolean)
    .flatMap((declaration) => {
      const separator = declaration.indexOf(":");
      if (separator < 1) return [];
      const property = declaration.slice(0, separator).trim().toLowerCase();
      const value = declaration.slice(separator + 1).trim();
      if (!allowedStyleProperties.has(property)) return [];
      if (isUnsafeStyleValue(value)) return [];
      if (
        opts.stripLightBackgrounds &&
        isBackgroundProperty(property) &&
        isLightNeutralBackground(value)
      ) {
        return [];
      }
      if (opts.stripDarkTextColors && property === "color" && isDarkTextColor(value)) {
        return [];
      }
      return [`${property}: ${value}`];
    })
    .join("; ");
}

function isBackgroundProperty(property: string): boolean {
  return property === "background" || property === "background-color";
}

function isLightNeutralBackground(value: string): boolean {
  const normalized = value
    .toLowerCase()
    .replace(/!important/g, "")
    .trim();
  if (normalized === "transparent" || normalized === "none") return false;
  if (/\b(white|whitesmoke|snow|ivory|seashell|linen|oldlace|floralwhite)\b/.test(normalized)) {
    return true;
  }
  return isLightNeutralRgb(readBrowserColor(normalized)?.rgb);
}

function isDarkTextColor(value: string): boolean {
  const rgb = readBrowserColor(value)?.rgb;
  return isDarkRgb(rgb);
}

function readableNeutralForeground(foreground: string, background: string): string | undefined {
  const fg = readBrowserColor(foreground);
  const bg = readBrowserColor(background);
  if (!fg || !bg || bg.alpha < 1) return undefined;
  const [red, green, blue] = fg.rgb;
  if (Math.max(red, green, blue) - Math.min(red, green, blue) > 12) return undefined;
  return contrastRatio(fg.rgb, bg.rgb) < 4.5 ? "#6c6c6c" : undefined;
}

function contrastRatio(
  foreground: [number, number, number],
  background: [number, number, number],
): number {
  const first = relativeLuminance(foreground);
  const second = relativeLuminance(background);
  return (Math.max(first, second) + 0.05) / (Math.min(first, second) + 0.05);
}

function relativeLuminance([red, green, blue]: [number, number, number]): number {
  const linear = [red, green, blue].map((value) => {
    const channel = value / 255;
    return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
  });
  return linear[0]! * 0.2126 + linear[1]! * 0.7152 + linear[2]! * 0.0722;
}

type ParsedColor = { rgb: [number, number, number]; alpha: number };

const NAMED_COLORS: Readonly<Record<string, ParsedColor>> = {
  transparent: { rgb: [0, 0, 0], alpha: 0 },
  black: { rgb: [0, 0, 0], alpha: 1 },
  white: { rgb: [255, 255, 255], alpha: 1 },
  whitesmoke: { rgb: [245, 245, 245], alpha: 1 },
  snow: { rgb: [255, 250, 250], alpha: 1 },
  ivory: { rgb: [255, 255, 240], alpha: 1 },
  seashell: { rgb: [255, 245, 238], alpha: 1 },
  linen: { rgb: [250, 240, 230], alpha: 1 },
  oldlace: { rgb: [253, 245, 230], alpha: 1 },
  floralwhite: { rgb: [255, 250, 240], alpha: 1 },
  ghostwhite: { rgb: [248, 248, 255], alpha: 1 },
  aliceblue: { rgb: [240, 248, 255], alpha: 1 },
  mintcream: { rgb: [245, 255, 250], alpha: 1 },
  azure: { rgb: [240, 255, 255], alpha: 1 },
  beige: { rgb: [245, 245, 220], alpha: 1 },
  gainsboro: { rgb: [220, 220, 220], alpha: 1 },
  lightgray: { rgb: [211, 211, 211], alpha: 1 },
  lightgrey: { rgb: [211, 211, 211], alpha: 1 },
  silver: { rgb: [192, 192, 192], alpha: 1 },
  darkgray: { rgb: [169, 169, 169], alpha: 1 },
  darkgrey: { rgb: [169, 169, 169], alpha: 1 },
  gray: { rgb: [128, 128, 128], alpha: 1 },
  grey: { rgb: [128, 128, 128], alpha: 1 },
  dimgray: { rgb: [105, 105, 105], alpha: 1 },
  dimgrey: { rgb: [105, 105, 105], alpha: 1 },
  slategray: { rgb: [112, 128, 144], alpha: 1 },
  slategrey: { rgb: [112, 128, 144], alpha: 1 },
  darkslategray: { rgb: [47, 79, 79], alpha: 1 },
  darkslategrey: { rgb: [47, 79, 79], alpha: 1 },
  navy: { rgb: [0, 0, 128], alpha: 1 },
  blue: { rgb: [0, 0, 255], alpha: 1 },
  red: { rgb: [255, 0, 0], alpha: 1 },
  green: { rgb: [0, 128, 0], alpha: 1 },
  yellow: { rgb: [255, 255, 0], alpha: 1 },
  orange: { rgb: [255, 165, 0], alpha: 1 },
  purple: { rgb: [128, 0, 128], alpha: 1 },
  maroon: { rgb: [128, 0, 0], alpha: 1 },
  teal: { rgb: [0, 128, 128], alpha: 1 },
  olive: { rgb: [128, 128, 0], alpha: 1 },
};

const COLOR_CACHE = new Map<string, ParsedColor | null>();
const COLOR_CACHE_MAX = 512;

function clampChannel(value: number): number {
  return Math.max(0, Math.min(255, Math.round(value)));
}

function parseAlpha(raw: string | undefined): number {
  if (!raw) return 1;
  const trimmed = raw.trim();
  const parsed = Number.parseFloat(trimmed);
  if (!Number.isFinite(parsed)) return 1;
  const normalized = trimmed.endsWith("%") ? parsed / 100 : parsed;
  return Math.max(0, Math.min(1, normalized));
}

function parseRgbChannel(raw: string): number | null {
  const trimmed = raw.trim();
  const parsed = Number.parseFloat(trimmed);
  if (!Number.isFinite(parsed)) return null;
  return clampChannel(trimmed.endsWith("%") ? (parsed / 100) * 255 : parsed);
}

function hslToRgb(h: number, s: number, l: number): [number, number, number] {
  const hue = ((h % 360) + 360) % 360;
  const sat = Math.max(0, Math.min(1, s));
  const light = Math.max(0, Math.min(1, l));
  const c = (1 - Math.abs(2 * light - 1)) * sat;
  const x = c * (1 - Math.abs(((hue / 60) % 2) - 1));
  const m = light - c / 2;
  let r = 0;
  let g = 0;
  let b = 0;
  if (hue < 60) [r, g, b] = [c, x, 0];
  else if (hue < 120) [r, g, b] = [x, c, 0];
  else if (hue < 180) [r, g, b] = [0, c, x];
  else if (hue < 240) [r, g, b] = [0, x, c];
  else if (hue < 300) [r, g, b] = [x, 0, c];
  else [r, g, b] = [c, 0, x];
  return [clampChannel((r + m) * 255), clampChannel((g + m) * 255), clampChannel((b + m) * 255)];
}

function parseCssColor(raw: string): ParsedColor | null {
  const normalized = raw
    .trim()
    .toLowerCase()
    .replace(/\s*!important\s*$/, "")
    .trim();
  if (!normalized) return null;
  const named = NAMED_COLORS[normalized];
  if (named) return named;

  const hex = normalized.match(/^#([0-9a-f]{3}|[0-9a-f]{4}|[0-9a-f]{6}|[0-9a-f]{8})$/);
  if (hex) {
    const digits = hex[1]!;
    if (digits.length === 3 || digits.length === 4) {
      const r = Number.parseInt(digits[0]! + digits[0]!, 16);
      const g = Number.parseInt(digits[1]! + digits[1]!, 16);
      const b = Number.parseInt(digits[2]! + digits[2]!, 16);
      const a = digits.length === 4 ? Number.parseInt(digits[3]! + digits[3]!, 16) / 255 : 1;
      return { rgb: [r, g, b], alpha: a };
    }
    const r = Number.parseInt(digits.slice(0, 2), 16);
    const g = Number.parseInt(digits.slice(2, 4), 16);
    const b = Number.parseInt(digits.slice(4, 6), 16);
    const a = digits.length === 8 ? Number.parseInt(digits.slice(6, 8), 16) / 255 : 1;
    return { rgb: [r, g, b], alpha: a };
  }

  const rgbMatch = normalized.match(/^rgba?\(([^)]+)\)$/);
  if (rgbMatch) {
    const parts = rgbMatch[1]!.split(/[\s,/]+/).filter(Boolean);
    if (parts.length < 3) return null;
    const r = parseRgbChannel(parts[0]!);
    const g = parseRgbChannel(parts[1]!);
    const b = parseRgbChannel(parts[2]!);
    if (r === null || g === null || b === null) return null;
    return { rgb: [r, g, b], alpha: parseAlpha(parts[3]) };
  }

  const hslMatch = normalized.match(/^hsla?\(([^)]+)\)$/);
  if (hslMatch) {
    const parts = hslMatch[1]!.split(/[\s,/]+/).filter(Boolean);
    if (parts.length < 3) return null;
    const h = Number.parseFloat(parts[0]!);
    const s = Number.parseFloat(parts[1]!) / 100;
    const l = Number.parseFloat(parts[2]!) / 100;
    if (!Number.isFinite(h) || !Number.isFinite(s) || !Number.isFinite(l)) return null;
    return { rgb: hslToRgb(h, s, l), alpha: parseAlpha(parts[3]) };
  }

  return null;
}

function readBrowserColor(value: string): ParsedColor | undefined {
  const key = value.trim().toLowerCase();
  const cached = COLOR_CACHE.get(key);
  if (cached !== undefined) return cached ?? undefined;
  const parsed = parseCssColor(key);
  if (COLOR_CACHE.size >= COLOR_CACHE_MAX) COLOR_CACHE.clear();
  COLOR_CACHE.set(key, parsed);
  return parsed ?? undefined;
}

function isLightNeutralRgb(rgb: [number, number, number] | undefined): boolean {
  if (!rgb) return false;
  const [red, green, blue] = rgb;
  return (
    red >= 235 &&
    green >= 235 &&
    blue >= 235 &&
    Math.max(red, green, blue) - Math.min(red, green, blue) <= 18
  );
}

function isDarkRgb(rgb: [number, number, number] | undefined): boolean {
  if (!rgb) return false;
  const [red, green, blue] = rgb;
  return (red * 0.2126 + green * 0.7152 + blue * 0.0722) / 255 < 0.45;
}

function isUnsafeStyleValue(value: string): boolean {
  if (value.includes("\\")) return true;
  return /(?:url|image-set|image|cross-fade|src|expression)\s*\(|@import|javascript:|vbscript:|data:|-moz-binding/i.test(
    value,
  );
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
