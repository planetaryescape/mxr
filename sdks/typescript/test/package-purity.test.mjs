import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const pkgRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");

test("package.json has zero runtime deps, public publish metadata, sideEffects false, and valid exports targets", () => {
  const pkg = JSON.parse(readFileSync(join(pkgRoot, "package.json"), "utf8"));
  assert.notEqual(pkg.private, true);
  assert.equal(pkg.publishConfig?.access, "public");
  assert.equal(pkg.type, "module");
  assert.equal(pkg.sideEffects, false);
  assert.equal(pkg.dependencies, undefined);
  assert.ok(existsSync(join(pkgRoot, "LICENSE-MIT")), "missing LICENSE-MIT");
  assert.ok(existsSync(join(pkgRoot, "LICENSE-APACHE")), "missing LICENSE-APACHE");

  for (const [subpath, target] of Object.entries(pkg.exports)) {
    assert.equal(typeof target, "object", `export ${subpath} must be conditional object`);
    const keys = Object.keys(target);
    assert.equal(keys[0], "types", `export ${subpath} must list "types" first`);
    for (const [condition, relPath] of Object.entries(target)) {
      const fullPath = join(pkgRoot, relPath);
      assert.ok(existsSync(fullPath), `missing export target for ${subpath} (${condition}): ${relPath}`);
    }
  }
});

test("every entrypoint loads from CommonJS and resolves types without exports support", () => {
  const pkg = JSON.parse(readFileSync(join(pkgRoot, "package.json"), "utf8"));
  const require = createRequire(import.meta.url);
  for (const [subpath, target] of Object.entries(pkg.exports)) {
    assert.ok(require(join(pkgRoot, target.default)), subpath);
    assert.equal(require.resolve(`mxr-sdk${subpath.slice(1)}`), join(pkgRoot, target.default));
    if (subpath !== ".") {
      assert.deepEqual(pkg.typesVersions["*"][subpath.slice(2)], [target.types]);
    }
  }
});

test("browser entrypoints contain zero node:* imports, zero NodeJS types, and zero any leaks", () => {
  const browserFiles = [
    "dist/index.js",
    "dist/index.d.ts",
    "dist/client.js",
    "dist/client.d.ts",
    "dist/errors.js",
    "dist/errors.d.ts",
    "dist/events.js",
    "dist/events.d.ts",
    "dist/localToken.js",
    "dist/localToken.d.ts",
    "dist/protocol.js",
    "dist/protocol.d.ts",
    "dist/sse.js",
    "dist/sse.d.ts",
    "dist/testing.js",
    "dist/testing.d.ts",
    "dist/workflows.js",
    "dist/workflows.d.ts",
    "dist/workspace.js",
    "dist/workspace.d.ts",
  ];

  for (const rel of browserFiles) {
    const content = readFileSync(join(pkgRoot, rel), "utf8");
    assert.doesNotMatch(content, /["']node:/, `${rel} must not import node:* modules`);
    assert.doesNotMatch(content, /\bNodeJS\./, `${rel} must not reference NodeJS namespace`);
    if (rel.endsWith(".d.ts")) {
      assert.doesNotMatch(content, /:\s*any\b|<any>/, `${rel} must not leak any in declarations`);
    }
  }

  for (const nodeDecl of [
    "dist/node.d.ts",
    "dist/discovery.d.ts",
    "dist/local.d.ts",
    "dist/connection.d.ts",
    "dist/ipc.d.ts",
  ]) {
    const content = readFileSync(join(pkgRoot, nodeDecl), "utf8");
    assert.doesNotMatch(content, /\bNodeJS\./, `${nodeDecl} must not require @types/node`);
    assert.doesNotMatch(content, /:\s*any\b|<any>/, `${nodeDecl} must not leak any`);
  }
});
