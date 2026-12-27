/* @vitest-environment jsdom */

import { render, screen } from "@testing-library/react";
import { expect, test, vi } from "vitest";

import { PageTabs } from "./Page";

test("the tabs can be reached by key when the address names no tab", () => {
  render(
    <PageTabs
      label="Views"
      value={"nothing" as string}
      tabs={[
        { id: "one", label: "One" },
        { id: "two", label: "Two" },
      ]}
      onChange={vi.fn<(id: string) => void>()}
    />,
  );
  expect(screen.getAllByRole("tab").map((tab) => tab.tabIndex)).toEqual([0, -1]);
  expect(screen.queryByRole("tab", { selected: true })).toBeNull();
});
