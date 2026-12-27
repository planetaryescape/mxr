/* @vitest-environment jsdom */
import { afterEach, expect, test } from "vitest";

import { readSelectedText, searchForSelection } from "./selectedText";

Range.prototype.getBoundingClientRect = () => new DOMRect(10, 20, 30, 12);

function select(html: string, selector: string) {
  document.body.innerHTML = html;
  document.getSelection()?.selectAllChildren(document.querySelector(selector)!);
}

afterEach(() => {
  document.getSelection()?.removeAllRanges();
  document.body.innerHTML = "";
});

test("one word searches as it is; anything else searches as an exact phrase", () => {
  expect(searchForSelection("  invoice ")).toBe("invoice");
  expect(searchForSelection("launch\n  checklist")).toBe('"launch checklist"');
  expect(searchForSelection("Re: from:maya")).toBe('"Re: from:maya"');
  expect(searchForSelection('the "final" plan')).toBe('"the final plan"');
  expect(searchForSelection(" \n ")).toBe("");
  for (const word of ["or", "AND", "Not", "around"])
    expect(searchForSelection(word)).toBe(`"${word}"`);
});

test("a long selection is cut at a word", () => {
  const search = searchForSelection("launch ".repeat(60));
  expect(search.length).toBeLessThanOrEqual(122);
  expect(search.endsWith('launch"')).toBe(true);
});

test("reads selected text on the page but leaves boxes you type in alone", () => {
  select("<p>Launch checklist</p>", "p");
  expect(readSelectedText()).toMatchObject({ text: "Launch checklist", hasOwnMenu: false });
  select('<div contenteditable="true"><p>Draft words</p></div>', "p");
  expect(readSelectedText()).toBeNull();
});

test("a selection that cuts a word searches for the whole word", () => {
  document.body.innerHTML = "<p>Good question. My view is that we wait.</p>";
  const text = document.querySelector("p")!.firstChild!;
  document.getSelection()?.setBaseAndExtent(text, 2, text, 16);
  expect(readSelectedText()?.text).toBe("Good question. My");
  document.getSelection()?.setBaseAndExtent(text, 5, text, 15);
  expect(readSelectedText()?.text).toBe("question.");
});

test("Reading keeps its own menu for selected text", () => {
  select('<div data-selection-menu=""><p>A line to keep</p></div>', "p");
  expect(readSelectedText()?.hasOwnMenu).toBe(true);
});
