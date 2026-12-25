import { createHash } from "node:crypto";

import type { Plugin, Rollup } from "vite";

type Bundle = Rollup.OutputBundle;

const ROUTE_COMPONENT = /\/src\/routes\/([^/]+)\.tsx\?tsr-split=component$/;

interface RouteCode {
  path: string[];
  files: string[];
}

function staticImports(bundle: Bundle, file: string, found = new Set<string>()): Set<string> {
  const chunk = bundle[file];
  if (chunk?.type !== "chunk" || found.has(file)) return found;
  found.add(file);
  for (const next of chunk.imports) staticImports(bundle, next, found);
  return found;
}

const specificity = (path: string[]) =>
  path.map((part) => (part === "$" ? "2" : part.startsWith("$") ? "1" : "0")).join("");

export function routeCode(bundle: Bundle): RouteCode[] {
  const chunks = Object.values(bundle).filter((item) => item.type === "chunk");
  const entry = chunks.find((chunk) => chunk.isEntry);
  const loaded = entry ? staticImports(bundle, entry.fileName) : new Set<string>();
  const own = new Map<string, Set<string>>();
  for (const chunk of chunks) {
    for (const id of chunk.moduleIds) {
      const name = ROUTE_COMPONENT.exec(id)?.[1];
      if (name) own.set(name, staticImports(bundle, chunk.fileName));
    }
  }
  return [...own.keys()]
    .map((name) => {
      const path = name.split(".").filter((part) => part !== "index");
      const files = new Set<string>();
      for (let length = 1; length <= path.length; length++) {
        for (const file of own.get(path.slice(0, length).join(".")) ?? []) files.add(file);
      }
      for (const file of own.get(name) ?? []) files.add(file);
      return { path, files: [...files].filter((file) => !loaded.has(file)) };
    })
    .filter((route) => route.files.length > 0)
    .toSorted((a, b) => specificity(a.path).localeCompare(specificity(b.path)));
}

export function routeCodeScript(routes: RouteCode[], base: string): string {
  const files = [...new Set(routes.flatMap((route) => route.files))];
  const table = routes.map((route) => [
    route.path.map((part) => (part === "$" ? "**" : part.startsWith("$") ? "*" : part)),
    route.files.map((file) => files.indexOf(file)),
  ]);
  return `(() => {
  const files = ${JSON.stringify(files)};
  const routes = ${JSON.stringify(table)};
  let path = location.pathname.split("/").filter(Boolean);
  if (path.length === 0) {
    let home;
    try {
      home = JSON.parse(localStorage.getItem("mxr.uiPrefs")).state.home;
    } catch {}
    path = home === "inbox" ? ["m", "inbox"] : ["now"];
  }
  const route = routes.find(([parts]) =>
    parts.at(-1) === "**"
      ? parts.slice(0, -1).every((part, at) => part === path[at])
      : parts.length === path.length && parts.every((part, at) => part === "*" || part === path[at]),
  );
  for (const at of route?.[1] ?? []) {
    const link = document.createElement("link");
    link.rel = "modulepreload";
    link.crossOrigin = "";
    link.href = ${JSON.stringify(base)} + files[at];
    document.head.append(link);
  }
})();
`;
}

export function routeCodePlugin(): Plugin {
  let base = "/";
  return {
    name: "mxr-route-code",
    apply: "build",
    enforce: "post",
    configResolved(config) {
      base = config.base;
    },
    generateBundle(_options, bundle) {
      const page = bundle["index.html"];
      if (page?.type !== "asset") return;
      const source = routeCodeScript(routeCode(bundle), base);
      const hash = createHash("sha256").update(source).digest("hex").slice(0, 8);
      const fileName = `assets/route-code-${hash}.js`;
      this.emitFile({ type: "asset", fileName, source });
      page.source = String(page.source).replace(
        /<script type="module"/,
        `<script async fetchpriority="high" src="${base}${fileName}"></script>\n    $&`,
      );
    },
  };
}
