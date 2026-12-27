/* @vitest-environment jsdom */

import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";

import { TooltipProvider } from "@/components/ui/tooltip";
import { takeCursor } from "@/lib/keys/letterFocus";

import { CodeMirrorComposeEditor } from "./codemirror/CodeMirrorComposeEditor";
import { TiptapComposeEditor } from "./tiptap/TiptapComposeEditor";

beforeEach(() => {
  Range.prototype.getClientRects = () => document.createElement("div").getClientRects();
  Range.prototype.getBoundingClientRect = () => new DOMRect();
});
afterEach(cleanup);

const nothing = () => undefined;

describe.each([
  ["Plain text", CodeMirrorComposeEditor],
  ["Rich text", TiptapComposeEditor],
])("%s", (_name, Editor) => {
  const page = (focusNonce: number) => (
    <TooltipProvider>
      <input aria-label="Search" />
      <div data-compose-surface>
        <Editor
          value="Hello"
          focusNonce={focusNonce}
          onChange={nothing}
          onSave={nothing}
          onSend={nothing}
          onDiscard={nothing}
        />
      </div>
    </TooltipProvider>
  );
  const text = () => screen.findByRole("textbox", { name: "Message body" });

  test("takes the cursor when it is asked to", async () => {
    const { rerender } = render(page(0));
    rerender(page(1));
    const body = await text();
    await waitFor(() => expect(body).toHaveFocus());
  });

  test("leaves the cursor in a search that the person types in", async () => {
    const { rerender } = render(page(0));
    screen.getByLabelText("Search").focus();
    rerender(page(1));
    await text();
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(screen.getByLabelText("Search")).toHaveFocus();
  });

  test("takes the cursor back at once for a key", async () => {
    render(page(0));
    const body = await text();
    takeCursor(body);
    expect(body).toHaveFocus();
  });
});
