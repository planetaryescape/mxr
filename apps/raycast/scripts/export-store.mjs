import { execFileSync } from "node:child_process";
import { cpSync, globSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { format } from "prettier";

const app = fileURLToPath(new URL("../", import.meta.url));
const web = resolve(app, "../web");
const {
  default: generate,
  astToString,
  walk,
} = createRequire(join(web, "package.json"))("openapi-typescript");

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

function selectSchemas(source) {
  const { schemas } = JSON.parse(read("../../site/public/openapi.json")).components;
  const replies = new Set(Array.from(source.matchAll(/\bReply<"(\w+)">/g), (match) => match[1]));
  const names = new Set(Array.from(source.matchAll(/\bSchemas\["(\w+)"\]/g), (match) => match[1]));
  const response = schemas.ResponseData;
  response.oneOf = response.oneOf.filter((item) => replies.has(item.properties.kind.enum[0]));
  if (response.oneOf.length !== replies.size)
    throw new Error("Unknown Raycast reply in the bridge schema.");
  const selected = {};
  for (const name of names) {
    if (!schemas[name]) throw new Error("Missing bridge schema " + name);
    selected[name] = schemas[name];
    walk(schemas[name], ({ $ref }) => {
      if ($ref) names.add($ref.split("/").at(-1));
    });
  }
  return selected;
}

mkdirSync(dirname(target), { recursive: true });
mkdirSync(target);
for (const file of [
  "README.md",
  "CHANGELOG.md",
  ".gitignore",
  ".prettierignore",
  "eslint.config.js",
  "media/now.jpg",
  "media/search.jpg",
  "media/actions.jpg",
  "media/widgets.jpg",
  ...globSync("metadata/*.png", { cwd: app }),
  "package-lock.json",
  "src/keymap.generated.json",
]) {
  cpSync(join(app, file), join(target, file));
}
write(".prettierrc", JSON.stringify(config, null, 2) + "\n");

const manifest = JSON.parse(read("package.json"));
const icons = new Set([manifest.icon, ...manifest.commands.map((command) => command.icon)]);
for (const icon of icons) cpSync(join(app, "assets", icon), join(target, "assets", icon));
manifest.scripts.publish = "ray publish";
delete manifest.scripts.test;
delete manifest.scripts.typecheck;
delete manifest.devDependencies["react-test-renderer"];
write("package.json", JSON.stringify(manifest, null, 2) + "\n");
execFileSync(
  "npm",
  ["install", "--package-lock-only", "--ignore-scripts", "--no-audit", "--no-fund"],
  {
    cwd: target,
    stdio: "inherit",
  },
);
const tsconfig = JSON.parse(read("tsconfig.json"));
tsconfig.compilerOptions.baseUrl = "./src/shared";
write("tsconfig.json", JSON.stringify(tsconfig, null, 2) + "\n");

let source = "";
for (const file of globSync("src/**/*.{ts,tsx}", { cwd: app }).sort()) {
  const text = read(file).replaceAll("../../../web/src/", "../shared/");
  source += text;
  await formatFile(file, text);
}
for (const file of [
  "thread/textSegments.ts",
  "compose/assist/proof.ts",
  "compose/assist/textRegion.ts",
  "compose/assist/types.ts",
]) {
  const text = read("../web/src/features/" + file);
  source += text;
  await formatFile("src/shared/features/" + file, text);
}
const ast = await generate({
  openapi: "3.1.0",
  info: { title: "mxr", version: "1" },
  paths: {},
  components: { schemas: selectSchemas(source) },
});
await formatFile(
  "src/shared/api/generated.ts",
  astToString(ast, { formatOptions: { removeComments: true } }),
);
