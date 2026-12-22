#!/usr/bin/env node

import { spawnSync } from "node:child_process";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(here, "../../..");
const target = resolve(repoRoot, "packages/mxr-client/src/generated.ts");

console.info("[gen:types] building OpenAPI spec exporter…");
const build = spawnSync(
  "cargo",
  [
    "build",
    "--quiet",
    "--example",
    "dump_openapi_spec",
    "-p",
    "mxr-web",
    "--target-dir",
    "target-cli",
  ],
  { cwd: repoRoot, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] },
);
if (build.status !== 0) {
  console.error("[gen:types] cargo build failed");
  process.exit(build.status ?? 1);
}

const dump = spawnSync(resolve(repoRoot, "target-cli/debug/examples/dump_openapi_spec"), [], {
  cwd: repoRoot,
  encoding: "utf8",
  stdio: ["ignore", "pipe", "inherit"],
  // The spec is past spawnSync's 1 MiB default.
  maxBuffer: 64 * 1024 * 1024,
});
if (dump.status !== 0) {
  console.error(
    `[gen:types] dumping the spec failed: ${dump.error?.message ?? `exit ${dump.status}`}`,
  );
  process.exit(dump.status ?? 1);
}

mkdirSync(dirname(target), { recursive: true });

const tmpRawSpec = resolve(here, "..", ".openapi-spec.raw.tmp.json");
const tmpSpec = resolve(here, "..", ".openapi-spec.tmp.json");
writeFileSync(tmpRawSpec, dump.stdout);

const prep = spawnSync(
  process.execPath,
  [resolve(here, "prepare-openapi-for-ts.mjs"), tmpRawSpec, tmpSpec],
  { cwd: repoRoot, stdio: "inherit" },
);
if (prep.status !== 0) {
  console.error("[gen:types] prepare-openapi-for-ts failed");
  process.exit(prep.status ?? 1);
}

console.info("[gen:types] running openapi-typescript…");
const gen = spawnSync(
  "npx",
  ["--yes", "openapi-typescript", tmpSpec, "--output", target, "--default-non-nullable", "false"],
  {
    cwd: resolve(here, ".."),
    stdio: "inherit",
  },
);
if (gen.status !== 0) {
  console.error("[gen:types] openapi-typescript failed");
  process.exit(gen.status ?? 1);
}

const format = spawnSync(
  "npx",
  ["--no-install", "prettier", "--tab-width", "4", "--write", target],
  {
    cwd: resolve(here, ".."),
    stdio: "inherit",
  },
);
rmSync(tmpRawSpec, { force: true });
rmSync(tmpSpec, { force: true });
if (format.status !== 0) process.exit(format.status ?? 1);

console.info(`[gen:types] wrote ${target}`);
