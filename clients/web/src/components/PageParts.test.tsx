/* @vitest-environment jsdom */

import { render, screen } from "@testing-library/react";
import { expect, test } from "vitest";

import { PageSkeleton } from "./PageParts";

test("PageSkeleton places role=status on a div wrapper rather than a ul", () => {
  render(<PageSkeleton rows={3} shown label="Loading All Mail" />);

  const status = screen.getByRole("status", { name: "Loading All Mail" });
  expect(status.tagName).toBe("DIV");
  expect(status).toHaveAttribute("aria-busy", "true");
  const list = status.querySelector("ul");
  expect(list).not.toBeNull();
  expect(list).not.toHaveAttribute("role");
});
