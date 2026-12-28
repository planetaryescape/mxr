/* @vitest-environment jsdom */

import { act, fireEvent, render, screen } from "@testing-library/react";
import type { Editor } from "@tiptap/react";
import { StrictMode, useLayoutEffect, type ComponentProps } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { TooltipProvider } from "@/components/ui/tooltip";

import { TiptapComposeEditor, normalizePastedTables } from "./TiptapComposeEditor";
import { letterDoc, letterSource } from "./letterMarkdown";

beforeEach(() => {
  Range.prototype.getClientRects = () => document.createElement("div").getClientRects();
  Range.prototype.getBoundingClientRect = () => new DOMRect();
});
afterEach(() => vi.useRealTimers());

const nothing = () => undefined;

function letter(props: Partial<ComponentProps<typeof TiptapComposeEditor>> = {}) {
  return (
    <TooltipProvider>
      <TiptapComposeEditor
        value={"Hello **Noor**.\n\n- bread\n- milk"}
        onChange={nothing}
        onSave={nothing}
        onSend={nothing}
        onDiscard={nothing}
        {...props}
      />
    </TooltipProvider>
  );
}

function SlowScreen() {
  useLayoutEffect(() => {
    vi.advanceTimersByTime(5);
  }, []);
  return null;
}

test.each([false, true])("the letter opens when the screen is slow (inline: %s)", (inline) => {
  vi.useFakeTimers();
  render(
    <>
      {letter({ inline })}
      <SlowScreen />
    </>,
  );
  expect(screen.getByRole("textbox", { name: "Message body" })).toHaveTextContent("Hello Noor.");
});

test("a letter that needs tidying opens again after a slow screen closed its editor", () => {
  vi.useFakeTimers();
  render(
    <StrictMode>
      {letter({ value: "Best,\nSam" })}
      <SlowScreen />
    </StrictMode>,
  );
  expect(screen.getByRole("textbox", { name: "Message body" })).toHaveTextContent("Best,Sam");
});

test("a formatted letter shows its formatting and keeps it after a change", async () => {
  const onChange = vi.fn<(value: string) => void>();
  render(letter({ onChange }));
  const body = await screen.findByRole("textbox", { name: "Message body" });
  expect(body.querySelector("strong")).toHaveTextContent("Noor");
  expect(screen.getAllByRole("listitem").map((item) => item.textContent)).toEqual([
    "bread",
    "milk",
  ]);
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Ordered list" }));
  });
  expect(onChange).toHaveBeenLastCalledWith("Hello **Noor**.\n\n1. bread\n2. milk");
});

test("a link is added in the letter's own form", async () => {
  const onChange = vi.fn<(value: string) => void>();
  render(letter({ value: "", onChange }));
  await screen.findByRole("textbox", { name: "Message body" });
  fireEvent.click(screen.getByRole("button", { name: "Link" }));
  const address = await screen.findByLabelText("Web or email address");
  fireEvent.change(address, { target: { value: "javascript:alert(1)" } });
  fireEvent.click(screen.getByRole("button", { name: "Add link" }));
  expect(screen.getByRole("alert")).toHaveTextContent("Type a web or email address.");
  expect(onChange).not.toHaveBeenCalled();
  fireEvent.change(address, { target: { value: "x.test/plan" } });
  fireEvent.click(screen.getByRole("button", { name: "Add link" }));
  expect(onChange).toHaveBeenLastCalledWith("[x.test/plan](https://x.test/plan)");
});

test("a link beside another link leaves the words of the first one", async () => {
  const onChange = vi.fn<(value: string) => void>();
  render(letter({ value: "[the plan](https://x.test)", onChange }));
  const body: HTMLElement & { editor?: Editor } = await screen.findByRole("textbox", {
    name: "Message body",
  });
  act(() => void body.editor?.commands.setTextSelection(9));
  fireEvent.click(screen.getByRole("button", { name: "Link" }));
  const address = await screen.findByLabelText("Web or email address");
  fireEvent.change(address, { target: { value: "y.test/two" } });
  fireEvent.click(screen.getByRole("button", { name: /(Add|Change) link/ }));
  expect(onChange).toHaveBeenLastCalledWith(
    "[the plan](https://x.test)[y.test/two](https://y.test/two)",
  );
});

test("a letter that opens again has its cursor in place at once", () => {
  const first = render(letter({ value: "Hello Noor" }));
  const body = (): HTMLElement & { editor?: Editor } =>
    screen.getByRole("textbox", { name: "Message body" });
  act(() => void body().editor?.commands.setTextSelection(6));
  first.unmount();
  render(letter({ value: "Hello Noor" }));
  expect(body().editor?.state.selection.from).toBe(6);
});

test("the send key sends from the rich text letter", async () => {
  const onSend = vi.fn<() => void>();
  render(letter({ onSend }));
  const body = await screen.findByRole("textbox", { name: "Message body" });
  fireEvent.keyDown(body, { key: "Enter", metaKey: true });
  expect(onSend).toHaveBeenCalledOnce();
});

test("a forward takes a note, and its original stays when the whole letter is cleared", async () => {
  const original =
    "---------- Forwarded message ----------\nFrom: Sam <sam@x.test>\nTo: me@x.test\n\n* one\n* two";
  const onChange = vi.fn<(value: string) => void>();
  render(letter({ value: original, forwards: true, onChange }));
  const body: HTMLElement & { editor?: Editor } = await screen.findByRole("textbox", {
    name: "Message body",
  });
  act(() => void body.editor?.chain().focus("end").insertContent("FYI").run());
  expect(onChange).toHaveBeenLastCalledWith(`FYI\n\n${original}`);
  act(() => void body.editor?.chain().selectAll().deleteSelection().run());
  expect(onChange).toHaveBeenLastCalledWith(original);
  act(() => void body.editor?.chain().selectAll().clearNodes().toggleBulletList().run());
  expect(onChange).toHaveBeenLastCalledWith(expect.stringContaining(original));
  act(() => void body.editor?.commands.undo());
  expect(onChange).toHaveBeenLastCalledWith(expect.stringContaining(original));
});

test("pasted HTML table keeps cell boundaries instead of running cells together", () => {
  const html =
    "<table><tr><th>City</th><th>Cost</th></tr><tr><td>Bath</td><td>40</td></tr></table>";
  const normalized = normalizePastedTables(html);
  expect(normalized).toBe("<p>City | Cost</p><p>Bath | 40</p>");
});

test("two adjacent numbered lists do not merge across editor switch", () => {
  const doc = {
    type: "doc",
    content: [
      {
        type: "orderedList",
        attrs: { start: 1 },
        content: [
          {
            type: "listItem",
            content: [{ type: "paragraph", content: [{ type: "text", text: "First" }] }],
          },
        ],
      },
      {
        type: "orderedList",
        attrs: { start: 1 },
        content: [
          {
            type: "listItem",
            content: [{ type: "paragraph", content: [{ type: "text", text: "Second" }] }],
          },
        ],
      },
    ],
  };
  const markdown = letterSource(doc);
  const roundTripped = letterDoc(markdown);
  expect(roundTripped.content?.map((node) => node.type)).toEqual(["orderedList", "orderedList"]);
});

test("typed task-like bullet items stay literal in Rich text and do not turn into checkboxes", () => {
  const doc = {
    type: "doc",
    content: [
      {
        type: "bulletList",
        content: [
          {
            type: "listItem",
            content: [{ type: "paragraph", content: [{ type: "text", text: "[ ] buy milk" }] }],
          },
          {
            type: "listItem",
            content: [{ type: "paragraph", content: [{ type: "text", text: "[x] done" }] }],
          },
        ],
      },
    ],
  };
  const markdown = letterSource(doc);
  expect(markdown).toContain("&#0091; ] buy milk");
  expect(markdown).toContain("&#0091;x] done");
  const roundTripped = letterDoc(markdown);
  expect(roundTripped.content?.[0]?.type).toBe("bulletList");
});

test("Shift+Mod+Enter triggers Send and archive in Rich text", async () => {
  const onSendAndArchive = vi.fn<() => void>();
  render(
    <TooltipProvider>
      <TiptapComposeEditor
        value="Hello"
        onChange={nothing}
        onSave={nothing}
        onSend={nothing}
        onSendAndArchive={onSendAndArchive}
        onDiscard={nothing}
      />
    </TooltipProvider>,
  );
  const body = await screen.findByRole("textbox", { name: "Message body" });
  fireEvent.keyDown(body, { key: "Enter", metaKey: true, shiftKey: true });
  expect(onSendAndArchive).toHaveBeenCalledOnce();
});

test("Bullet list works in a Rich text forward after Select all", async () => {
  const onChange = vi.fn<(value: string) => void>();
  const source = "Top note\n\n---------- Forwarded message ----------\nFrom: Sam\n\nOriginal";
  render(
    <TooltipProvider>
      <TiptapComposeEditor
        value={source}
        forwards
        onChange={onChange}
        onSave={nothing}
        onSend={nothing}
        onDiscard={nothing}
      />
    </TooltipProvider>,
  );
  const body = await screen.findByRole("textbox", { name: "Message body" });
  fireEvent.keyDown(body, { key: "a", metaKey: true });
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Bullet list" }));
  });
  expect(onChange).toHaveBeenLastCalledWith(
    "- Top note\n\n---------- Forwarded message ----------\nFrom: Sam\n\nOriginal",
  );
});
