import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";

const bin = process.argv[2];
if (!bin) throw new Error("Supply an mxr reference executable");

function readCommand(path) {
  const text = execFileSync(bin, [...path, "--help"], {
    env: { ...process.env, NO_COLOR: "1", MXR_DAEMON_AUTOSTART: "off" },
    encoding: "utf8",
  });
  const match = text.match(/^Usage: mxr(.*(?:\n +mxr .*)*)$/m);
  if (!match) throw new Error("Missing usage for " + path.join(" "));
  const about = text.slice(0, match.index).trim();
  const usage = match[1].trim();
  const groups = [];
  let rows;
  let current;
  const body = text.slice(match.index + match[0].length).trimEnd();
  for (const line of body.split("\n")) {
    if (!line) continue;
    if (/^\S.*:$/.test(line)) {
      rows = [];
      current = null;
      groups.push({ title: line.slice(0, -1), rows });
      continue;
    }
    if (/^ {10}/.test(line)) {
      if (!current) throw new Error(line);
      current.detail += (current.detail ? "\n" : "") + line.slice(10);
      continue;
    }
    if (!rows || !/^  /.test(line)) throw new Error(path.join(" ") + " unexpected " + line);
    const entry = line.slice(2).match(/^(\s*\S.*?)(?:  +(.*))?$/);
    if (!entry) throw new Error(line);
    current = { label: entry[1].trimEnd(), detail: entry[2] || "" };
    rows.push(current);
  }
  return { about, usage, groups };
}

const catalog = new Map();
function visit(path) {
  const key = path.join(" ");
  if (catalog.has(key) || path.length > 10) throw new Error("Invalid command path " + key);
  const entry = readCommand(path);
  catalog.set(key, entry);
  for (const row of entry.groups.find(s => s.title === "Commands")?.rows ?? []) {
    const child = row.label.trim();
    if (child === "help") continue;
    if (!/^[a-z][a-z0-9-]*$/.test(child)) throw new Error("Invalid command " + child);
    visit([...path, child]);
  }
}

visit([]);
writeFileSync(new URL("../../core/blood/commands.jsonl", import.meta.url),
  Array.from(catalog, ([path, item]) => JSON.stringify([path, item])).join("\n") + "\n");
console.log(catalog.size + " command descriptions");
