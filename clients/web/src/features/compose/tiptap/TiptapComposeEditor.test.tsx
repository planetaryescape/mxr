/* @vitest-environment jsdom */

import { act, fireEvent, render, screen } from "@testing-library/react";
import { useLayoutEffect, type ComponentProps } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { TooltipProvider } from "@/components/ui/tooltip";

import { TiptapComposeEditor } from "./TiptapComposeEditor";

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
  expect(onChange).toHaveBeenLastCalledWith("1. Hello **Noor**.\n\n- bread\n- milk");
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

test("the send key sends from the rich text letter", async () => {
  const onSend = vi.fn<() => void>();
  render(letter({ onSend }));
  const body = await screen.findByRole("textbox", { name: "Message body" });
  fireEvent.keyDown(body, { key: "Enter", metaKey: true });
  expect(onSend).toHaveBeenCalledOnce();
});
