/* @vitest-environment jsdom */
import { render, screen } from "@testing-library/react";
import { expect, test, vi } from "vitest";

import { HtmlMessage } from "./HtmlMessage";

vi.mock("./MessageBody", () => {
  throw new Error("Failed to fetch dynamically imported module");
});

test("shows the text of the email when the formatted view cannot load", async () => {
  vi.spyOn(console, "error").mockImplementation(() => undefined);
  render(<HtmlMessage html="<b>Lunch at one</b>" textInstead={<p>Lunch at one</p>} />);
  expect(await screen.findByText("Lunch at one")).toBeVisible();
});
