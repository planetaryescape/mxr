import { createHash } from "node:crypto";

import type { Plugin, Rollup } from "vite";

import { PROTOCOL_VERSION } from "../../../../sdks/typescript/src/protocol";

type Bundle = Rollup.OutputBundle;

const ROUTE_COMPONENT = /\/src\/routes\/([^/]+)\.tsx\?tsr-split=component$/;

const OPENED_WITH: Record<string, string> = {
  "messages.$threadId": "/src/features/messages/PersonPane.tsx",
};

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
  const codeOf = (module: string) =>
    chunks.find((chunk) => chunk.moduleIds.some((id) => id.endsWith(module)))?.fileName;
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
      const opened = OPENED_WITH[name] && codeOf(OPENED_WITH[name]);
      if (opened) for (const file of staticImports(bundle, opened)) files.add(file);
      return { path, files: [...files].filter((file) => !loaded.has(file)) };
    })
    .filter((route) => route.files.length > 0)
    .toSorted((a, b) => specificity(a.path).localeCompare(specificity(b.path)));
}

const FIRST_READS: [string, string[]][] = [
  ["now", ["/api/v1/mail/now?account={account}"]],
  ["messages", ["/api/v1/mail/people?account={account}"]],
  ["todos", ["/api/v1/mail/todos?account={account}&mark_seen=true"]],
  [
    "m/inbox",
    [
      "/api/v1/mail/mailbox?lens_kind=inbox&view={view}&limit=150&offset=0&account={account}",
      "/api/v1/mail/threads/{thread}?limit=50",
      "/api/v1/mail/threads/{thread}/context",
    ],
  ],
];

export function routeCodeScript(routes: RouteCode[], base: string): string {
  const files = [...new Set(routes.flatMap((route) => route.files))];
  const table = routes.map((route) => [
    route.path.map((part) => (part === "$" ? "**" : part.startsWith("$") ? "*" : part)),
    route.files.map((file) => files.indexOf(file)),
  ]);
  return `(() => {
  const files = ${JSON.stringify(files)};
  const routes = ${JSON.stringify(table)};
  const kept = (key) => {
    try {
      return localStorage.getItem(key);
    } catch {
      return null;
    }
  };
  let prefs = {};
  try {
    prefs = JSON.parse(kept("mxr.uiPrefs")).state ?? {};
  } catch {}
  let path = location.pathname.split("/").filter(Boolean);
  if (path.length === 0) path = prefs.home === "inbox" ? ["m", "inbox"] : ["now"];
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
  const token = kept("mxr.bridgeToken");
  const elsewhere = kept("mxr.bridgeUrl");
  if (!token || location.search || location.hash) return;
  if (elsewhere && elsewhere !== location.origin) return;
  const known = {
    account: prefs.accountScope,
    view: prefs.listMode ?? "threads",
    thread: path[0] === "m" && path.length === 3 ? path[2] : undefined,
  };
  const place = path.slice(0, path[0] === "m" ? 2 : path.length).join("/");
  const reads = new Map();
  for (const wanted of new Map(${JSON.stringify(FIRST_READS)}).get(place) ?? []) {
    if (wanted.includes("{thread}") && !known.thread) continue;
    const url = new URL(wanted.replace("{thread}", known.thread), location.origin);
    for (const [name, value] of [...url.searchParams]) {
      if (!value.startsWith("{")) continue;
      const needed = value.slice(1, -1);
      if (known[needed]) url.searchParams.set(name, known[needed]);
      else url.searchParams.delete(name);
    }
    const headers = {
      accept: "application/json",
      "x-mxr-protocol": "${PROTOCOL_VERSION}",
      authorization: "Bearer " + token,
    };
    const answer = fetch(url.href, { headers });
    answer.catch(() => {});
    reads.set(url.href, { token, at: performance.now(), answer });
  }
  if (reads.size > 0) window.mxrFirstReads = reads;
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
