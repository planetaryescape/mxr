import { describe, expect, test } from "vitest";

import { createEditorEchoes } from "./editorEchoes";

describe("createEditorEchoes", () => {
  test("a value the editor sent earlier never overwrites what was typed since", () => {
    const echoes = createEditorEchoes();
    echoes.sent("t");
    echoes.sent("th");
    expect(echoes.isEcho("t")).toBe(true);
    expect(echoes.isEcho("th")).toBe(true);
    expect(echoes.isEcho("t")).toBe(false);
  });

  test("a value from outside replaces the text", () => {
    const echoes = createEditorEchoes();
    echoes.sent("t");
    expect(echoes.isEcho("A saved draft")).toBe(false);
    expect(echoes.isEcho("t")).toBe(false);
  });
});
