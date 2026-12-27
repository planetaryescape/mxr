import { act, render, screen } from "@testing-library/react";
import { expect, test } from "vitest";

import { useLetterWayOut } from "./useLetterWayOut";

function Probe() {
  const way = useLetterWayOut();
  return (
    <>
      <output>{way ? `${way.key}: ${way.label}` : "none"}</output>
      <input aria-label="Filter" />
      <div data-compose-surface>
        <textarea aria-label="Letter" />
        <button type="button">Send</button>
        <div data-vim-keys>
          <textarea aria-label="Vim letter" />
        </div>
      </div>
      <div data-compose-surface data-stays-on-escape>
        <textarea aria-label="Queue letter" />
      </div>
    </>
  );
}

test("names the way out of the letter that has the caret, and nothing elsewhere", () => {
  render(<Probe />);
  const shown = (name: string, role = "textbox") => {
    act(() => screen.getByRole(role, { name }).focus());
    return screen.getByRole("status").textContent;
  };
  expect(shown("Letter")).toBe("Escape: save and close");
  expect(shown("Vim letter")).toBe("Tab: leave the text");
  expect(shown("Queue letter")).toBe("Escape: leave the text");
  expect(shown("Send", "button")).toBe("none");
  expect(shown("Filter")).toBe("none");
  shown("Letter");
  act(() => screen.getByRole("textbox", { name: "Letter" }).blur());
  expect(screen.getByRole("status").textContent).toBe("none");
});
