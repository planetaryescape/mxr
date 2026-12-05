import assert from "node:assert/strict";
import { globSync, readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

export function checkJourneys(journeys, specs) {
  const entries = Object.entries(journeys);
  const capabilities = new Set();
  for (const [spec, capability] of entries) {
    assert.match(spec, /^[a-z][a-z0-9-]*\.(?:spec|test)\.(?:[jt]sx?|[cm][jt]s)$/);
    assert.doesNotMatch(spec, /^(?:w\d+|milestone|spike)(?:-|\.)/, `Temporary E2E spec: ${spec}`);
    assert.match(capability, /^[a-z][a-z0-9-]*$/);
    assert.ok(!capabilities.has(capability), `Duplicate E2E capability: ${capability}`);
    capabilities.add(capability);
  }
  assert.deepEqual(
    entries.map(([spec]) => spec).sort(),
    specs.filter((spec) => spec !== "speed.spec.ts").sort(),
    "Register each E2E spec in e2e/journeys.json or extend an existing journey.",
  );
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const dir = new URL("../e2e/", import.meta.url);
  const journeys = JSON.parse(readFileSync(new URL("journeys.json", dir), "utf8"));
  const specs = globSync("**/*.{spec,test}.{ts,tsx,mts,cts,js,jsx,mjs,cjs}", { cwd: dir });
  checkJourneys(journeys, specs);
}
