/* @vitest-environment jsdom */

import { render, screen } from "@testing-library/react";
import { Suspense } from "react";
import { expect, test } from "vitest";

import { lazyNamed, loader } from "./lazyNamed";

function Picker() {
  return <p>picker</p>;
}

test("a preloaded component renders at once, with no fallback for React to hold", async () => {
  const load = loader(() => Promise.resolve({ Picker }));
  const Lazy = lazyNamed(load, "Picker");
  await load();
  render(
    <Suspense fallback={<p>waiting</p>}>
      <Lazy />
    </Suspense>,
  );
  expect(screen.getByText("picker")).toBeInTheDocument();
  expect(screen.queryByText("waiting")).toBeNull();
});
