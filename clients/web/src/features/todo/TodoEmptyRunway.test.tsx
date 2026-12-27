import { fireEvent, render, screen } from "@testing-library/react";
import { expect, test } from "vitest";

import type { TodoRunway } from "./api";
import { TodoEmptyRunway } from "./TodoEmptyRunway";

const lead = "Nothing is due now. 1 email might need you.";
const addOne = "t on any email adds one yourself.";

function show(waiting: TodoRunway["might_need_you"]) {
  render(
    <TodoEmptyRunway
      runway={{ might_need_you: waiting }}
      lead={lead}
      addOne={addOne}
      onOpenSource={() => {}}
    />,
  );
}

test("a page with an email that might need you never says nothing is here", () => {
  show([
    {
      thread_id: "thread-1",
      subject: "Can you check this?",
      sender_name: "Dana Reyes",
      sender_email: "dana@example.com",
      date: "2026-01-05T10:00:00Z",
      asks: {
        message_id: "message-1",
        units: [],
        input_fingerprint: "input-1",
        more_units: false,
        pending_body: false,
        policy_version: "policy-1",
      },
    },
  ]);
  expect(screen.getByText(lead)).toBeVisible();
  expect(screen.queryByText("Nothing here yet")).toBeNull();
  expect(screen.getByRole("region", { name: "Might need you" })).toHaveTextContent(
    /^Might need you 1/,
  );
  fireEvent.click(screen.getByTestId("might-need-you-toggle"));
  expect(screen.getByText(/^Dana Reyes · /)).toBeVisible();
});

test("a page with nothing at all says what lands here", () => {
  show([]);
  expect(screen.getByText("Nothing here yet")).toBeVisible();
  expect(screen.getByText(`${lead} ${addOne}`)).toBeVisible();
});
