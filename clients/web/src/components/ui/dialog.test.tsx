/* @vitest-environment jsdom */

import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useState } from "react";
import { expect, test } from "vitest";

import { Dialog, DialogContent, DialogDescription, DialogTitle } from "./dialog";

function Page() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <input aria-label="Search" onKeyDown={(event) => event.key === "k" && setOpen(true)} />
      <div tabIndex={-1} data-active-pane="true" aria-label="Inbox" role="region" />
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent>
          <DialogTitle>Commands</DialogTitle>
          <DialogDescription>Type a command</DialogDescription>
          <input aria-label="Command" autoFocus />
          <button type="button" onClick={() => setOpen(false)}>
            Run
          </button>
        </DialogContent>
      </Dialog>
    </>
  );
}

function openFromSearch() {
  render(<Page />);
  screen.getByLabelText("Search").focus();
  fireEvent.keyDown(screen.getByLabelText("Search"), { key: "k" });
  expect(screen.getByLabelText("Command")).toHaveFocus();
}

test("Escape gives the cursor back to the field that a dialog was opened from", async () => {
  openFromSearch();
  fireEvent.keyDown(screen.getByLabelText("Command"), { key: "Escape" });
  await waitFor(() => expect(screen.getByLabelText("Search")).toHaveFocus());
});

test("a dialog that did its work gives the keys to the page", async () => {
  openFromSearch();
  fireEvent.click(screen.getByRole("button", { name: "Run" }));
  await waitFor(() => expect(screen.getByLabelText("Inbox")).toHaveFocus());
});
