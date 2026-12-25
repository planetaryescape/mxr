const EXACT: Record<string, string> = {
  "application/pdf": "PDF",
  "application/zip": "Zip archives",
  "application/json": "Data files",
  "application/octet-stream": "Other files",
  "application/pkcs7-signature": "Signatures",
  "application/pgp-signature": "Signatures",
  "message/rfc822": "Forwarded emails",
  "text/calendar": "Calendar files",
  "text/csv": "Spreadsheets (CSV)",
  "text/html": "Web pages",
  "text/plain": "Plain text",
};

const FAMILIES: [RegExp, string][] = [
  [/wordprocessingml|msword|opendocument\.text/, "Documents"],
  [/spreadsheetml|ms-excel|opendocument\.spreadsheet/, "Spreadsheets"],
  [/presentationml|ms-powerpoint|opendocument\.presentation/, "Presentations"],
];

const GROUPS: Record<string, string> = {
  image: "Images",
  audio: "Audio",
  video: "Videos",
  font: "Fonts",
};

export function fileType(mime: string): string {
  const key = mime.toLowerCase();
  const known = EXACT[key] ?? FAMILIES.find(([pattern]) => pattern.test(key))?.[1];
  if (known) return known;
  const [group, kind = ""] = key.split("/");
  const name = GROUPS[group ?? ""];
  if (name) return kind ? `${name} (${kind.replace(/^x-/, "").toUpperCase()})` : name;
  return mime;
}
