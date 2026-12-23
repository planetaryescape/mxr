#!/usr/bin/env node

import { readFileSync, writeFileSync } from "node:fs";

const [inputPath, outputPath] = process.argv.slice(2);
if (!inputPath || !outputPath) {
  console.error("Usage: node prepare-openapi-for-ts.mjs <input.json> <output.json>");
  process.exit(1);
}

const spec = JSON.parse(readFileSync(inputPath, "utf8"));
const schemas = spec.components?.schemas ?? {};

const IPC_ONLY_ROOTS = new Set(["Request", "Response"]);
for (const name of IPC_ONLY_ROOTS) {
  delete schemas[name];
}

const PINNED_ROOTS = [
  "ResponseData",
  "DaemonEvent",
  "SequencedDaemonEvent",
  "MutationCommand",
  "MailboxLensKind",
  "AcceptedComposeDraft",
  "RecoveredComposeSession",
  "ContactSuggestion",
  "ContactsAutocompleteResponse",
  "ChangesResponse",
];

const reachable = new Set();
const queue = [];

function collectRefs(node) {
  if (!node || typeof node !== "object") return;
  if (Array.isArray(node)) {
    for (const item of node) collectRefs(item);
    return;
  }
  if (typeof node.$ref === "string" && node.$ref.startsWith("#/components/schemas/")) {
    const name = node.$ref.slice("#/components/schemas/".length);
    if (!reachable.has(name) && Object.hasOwn(schemas, name)) {
      reachable.add(name);
      queue.push(name);
    }
  }
  for (const value of Object.values(node)) {
    collectRefs(value);
  }
}

collectRefs(spec.paths);
for (const root of PINNED_ROOTS) {
  if (Object.hasOwn(schemas, root) && !reachable.has(root)) {
    reachable.add(root);
    queue.push(root);
  }
}
while (queue.length > 0) {
  const name = queue.shift();
  collectRefs(schemas[name]);
}

const prunedSchemas = {};
for (const key of Object.keys(schemas)) {
  if (reachable.has(key)) {
    prunedSchemas[key] = schemas[key];
  }
}
if (spec.components) {
  spec.components.schemas = prunedSchemas;
}

function stripDescriptions(node) {
  if (!node || typeof node !== "object") return;
  if (Array.isArray(node)) {
    for (const item of node) stripDescriptions(item);
    return;
  }
  if (typeof node.description === "string") {
    delete node.description;
  }
  for (const value of Object.values(node)) {
    stripDescriptions(value);
  }
}

stripDescriptions(spec.paths);
stripDescriptions(spec.components);

writeFileSync(outputPath, JSON.stringify(spec));
