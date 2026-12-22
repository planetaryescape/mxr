import { execFileSync } from "node:child_process";
import { cpSync, globSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { format } from "prettier";

const app = fileURLToPath(new URL("../", import.meta.url));

if (!process.argv[2]) throw new Error("Pass a new directory for the standalone extension.");
const target = resolve(process.argv[2]);
const read = (path) => readFileSync(join(app, path), "utf8");
const config = { ...JSON.parse(read(".prettierrc")), printWidth: 120 };

function write(file, content) {
  const path = join(target, file);
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, content, { flag: "wx" });
}

async function formatFile(file, content) {
  write(file, await format(content, { ...config, filepath: file }));
}

mkdirSync(dirname(target), { recursive: true });
mkdirSync(target);
cpSync(join(app, "ReplyComposer/Sources"), join(target, "ReplyComposer/Sources"), {
  recursive: true,
});
for (const file of [
  "ReplyComposer/Package.swift",
  "ReplyComposer/Package.resolved",
  "README.md",
  "CHANGELOG.md",
  ".gitignore",
  ".prettierignore",
  "eslint.config.js",
  "media/now.jpg",
  "media/search.jpg",
  "media/actions.jpg",
  "media/widgets.jpg",
  "media/reply.png",
  ...globSync("metadata/*.png", { cwd: app }),
  "src/keymap.generated.json",
]) {
  cpSync(join(app, file), join(target, file));
}
write(".prettierrc", JSON.stringify(config, null, 2) + "\n");

const manifest = JSON.parse(read("package.json"));
const icons = new Set([manifest.icon, ...manifest.commands.map((command) => command.icon)]);
for (const icon of icons) cpSync(join(app, "assets", icon), join(target, "assets", icon));
manifest.scripts.publish = "ray publish";
for (const script of [
  "sdk",
  "prebuild",
  "predev",
  "pretest",
  "pretypecheck",
  "test",
  "typecheck",
]) {
  delete manifest.scripts[script];
}
manifest.dependencies["mxr-client"] = JSON.parse(
  read("../../packages/mxr-client/package.json"),
).version;
delete manifest.devDependencies["react-test-renderer"];
write("package.json", JSON.stringify(manifest, null, 2) + "\n");
const lock = JSON.parse(read("package-lock.json"));
delete lock.packages["../../packages/mxr-client"];
delete lock.packages["node_modules/mxr-client"];
write("package-lock.json", JSON.stringify(lock, null, 2) + "\n");
execFileSync(
  "npm",
  ["install", "--package-lock-only", "--ignore-scripts", "--no-audit", "--no-fund"],
  {
    cwd: target,
    stdio: "inherit",
  },
);
const tsconfig = JSON.parse(read("tsconfig.json"));
delete tsconfig.compilerOptions.paths;
write("tsconfig.json", JSON.stringify(tsconfig, null, 2) + "\n");

for (const file of globSync("src/**/*.{ts,tsx}", { cwd: app }).sort()) {
  await formatFile(file, read(file).replaceAll("../../../web/src/", "../shared/"));
}
for (const file of [
  "thread/textSegments.ts",
  "compose/assist/proof.ts",
  "compose/assist/textRegion.ts",
  "compose/assist/types.ts",
]) {
  await formatFile(
    "src/shared/features/" + file,
    read("../web/src/features/" + file).replaceAll('"@/api/generated"', '"mxr-client"'),
  );
}
