import { afterEach, describe, expect, test } from "vitest";

import { routeCode, routeCodeScript } from "./routeCodePlugin";

type Bundle = Parameters<typeof routeCode>[0];

function chunk(fileName: string, routes: string[], imports: string[] = [], isEntry = false) {
  const moduleIds = routes.map((name) => `/app/src/routes/${name}.tsx?tsr-split=component`);
  return { type: "chunk", fileName, moduleIds, imports, isEntry };
}

const bundle = Object.fromEntries(
  [
    chunk("entry.js", [], ["react.js"], true),
    chunk("react.js", []),
    chunk("now.js", ["now"], ["rows.js", "react.js"]),
    chunk("rows.js", []),
    chunk("list.js", ["m.$mailbox"], ["rows.js"]),
    chunk("saved.js", ["m.saved.$slug"]),
    chunk("thread.js", ["m.$mailbox.$threadId"]),
    chunk("old.js", ["archive.$"]),
  ].map((item) => [item.fileName, item]),
) as unknown as Bundle;

function preloadedAt(path: string): string[] {
  window.history.replaceState(null, "", path);
  new Function(routeCodeScript(routeCode(bundle), "/"))();
  return [...document.head.querySelectorAll<HTMLLinkElement>('link[rel="modulepreload"]')]
    .map((link) => link.getAttribute("href") ?? "")
    .toSorted();
}

describe("the code a page asks for before the app starts", () => {
  afterEach(() => {
    document.head.innerHTML = "";
    window.localStorage.clear();
    window.history.replaceState(null, "", "/");
  });

  test.each([
    ["/now", ["/now.js", "/rows.js"]],
    ["/", ["/now.js", "/rows.js"]],
    ["/m/inbox", ["/list.js", "/rows.js"]],
    ["/m/inbox/t1", ["/list.js", "/rows.js", "/thread.js"]],
    ["/m/saved/work", ["/saved.js"]],
    ["/archive/a/b", ["/old.js"]],
    ["/nowhere", []],
  ])("%s", (path, files) => {
    expect(preloadedAt(path)).toEqual(files);
  });

  test("the start page follows the home setting", () => {
    window.localStorage.setItem("mxr.uiPrefs", JSON.stringify({ state: { home: "inbox" } }));
    expect(preloadedAt("/")).toEqual(["/list.js", "/rows.js"]);
  });
});
