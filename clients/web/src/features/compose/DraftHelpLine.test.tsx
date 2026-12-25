import { render, screen } from "@testing-library/react";
import { expect, test } from "vitest";

import { TooltipProvider } from "@/components/ui/tooltip";

import { DraftHelpLine } from "./DraftHelpLine";

const line = (offered: boolean, open = false) => (
  <DraftHelpLine
    offered={offered}
    open={open}
    onOpen={() => undefined}
    onClose={() => undefined}
    instruction=""
    onInstructionChange={() => undefined}
    placeholder="Say what to write"
    adjust={{}}
    onToggleAdjust={() => undefined}
    onSubmit={() => undefined}
    onPolish={() => undefined}
    generating={false}
    focusNonce={0}
    disabled={false}
    defaultModel=""
    modelChoices={[]}
    onModelChange={() => undefined}
  />
);

test("help with writing is offered only once something can write", () => {
  const { rerender } = render(line(false), { wrapper: TooltipProvider });
  expect(screen.queryByText("Draft for me")).toBeNull();
  rerender(line(true));
  expect(screen.getByText("Draft for me")).toBeVisible();
});
