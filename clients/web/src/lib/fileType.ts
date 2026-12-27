interface Name {
  one: string;
  many: string;
}

const named = (one: string, many = `${one}s`): Name => ({ one, many });

const EXACT: Record<string, Name> = {
  "application/pdf": named("PDF", "PDF"),
  "application/zip": named("Zip archive"),
  "application/json": named("Data file"),
  "application/octet-stream": named("File", "Other files"),
  "application/pkcs7-signature": named("Signature"),
  "application/pgp-signature": named("Signature"),
  "message/rfc822": named("Forwarded email"),
  "text/calendar": named("Calendar file"),
  "text/csv": named("Spreadsheet (CSV)", "Spreadsheets (CSV)"),
  "text/html": named("Web page"),
  "text/markdown": named("Markdown file"),
  "text/plain": named("Plain text", "Plain text"),
};

const FAMILIES: [RegExp, Name][] = [
  [/wordprocessingml|msword|opendocument\.text/, named("Document")],
  [/spreadsheetml|ms-excel|opendocument\.spreadsheet/, named("Spreadsheet")],
  [/presentationml|ms-powerpoint|opendocument\.presentation/, named("Presentation")],
];

const GROUPS: Record<string, Name> = {
  image: named("Image"),
  audio: named("Audio", "Audio"),
  video: named("Video"),
  font: named("Font"),
  text: named("Text", "Text"),
};

function known(mime: string): Name | null {
  const key = mime.toLowerCase();
  const name = EXACT[key] ?? FAMILIES.find(([pattern]) => pattern.test(key))?.[1];
  if (name) return name;
  const [group, kind = ""] = key.split("/");
  const wide = GROUPS[group ?? ""];
  if (!wide || !kind) return wide ?? null;
  const detail = ` (${kind.replace(/^x-/, "").toUpperCase()})`;
  return { one: wide.one + detail, many: wide.many + detail };
}

export function fileType(mime: string): string {
  return known(mime)?.many ?? mime;
}

export function fileKind(mime: string | null | undefined): string {
  return known((mime ?? "").split(";", 1)[0]?.trim() ?? "")?.one ?? "File";
}
