/* @vitest-environment jsdom */

import { render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { expect, test, vi } from "vitest";

import type { NowUpdatesCard } from "./api";
import { UpdatesRow } from "./NowRows";

vi.mock("@tanstack/react-router", () => ({
  Link: ({ children, ...props }: { children: ReactNode }) => <a {...props}>{children}</a>,
}));

test("UpdatesRow separates the single Needs a look item from other and routine notices", () => {
  const card: NowUpdatesCard = {
    headline: "1 notice needs a look",
    line: "1 notice needs a look",
    more_line: "+10 more, 34 routine",
    since: "2026-12-28T00:00:00Z",
    lines: [
      {
        id: "l-1",
        account_id: "acc-1",
        source_key: "google",
        source_name: "Google",
        fact: "Security alert on your account",
        fact_source: "subject",
        section: "needs_a_look",
        count: 1,
        latest_at: "2026-12-28T00:00:00Z",
        setting: "normal",
        signal: "alert",
      },
      {
        id: "l-2",
        account_id: "acc-1",
        source_key: "plausible",
        source_name: "Plausible",
        fact: "Weekly traffic summary",
        fact_source: "subject",
        section: "changed",
        count: 1,
        latest_at: "2026-12-28T00:00:00Z",
        setting: "normal",
        signal: "info",
      },
      {
        id: "l-3",
        account_id: "acc-1",
        source_key: "strava",
        source_name: "Strava",
        fact: "Weekly kudos",
        fact_source: "subject",
        section: "changed",
        count: 1,
        latest_at: "2026-12-28T00:00:00Z",
        setting: "normal",
        signal: "info",
      },
    ],
  } as unknown as NowUpdatesCard;

  render(
    <ul>
      <UpdatesRow
        item={{ kind: "updates", key: "updates", card }}
        index={0}
        lit={false}
        via="key"
        leaving={false}
        onSelect={() => undefined}
        onOpen={() => undefined}
        onDone={() => undefined}
        onLetGo={() => undefined}
      />
    </ul>,
  );

  expect(screen.getByTestId("now-updates-look")).toHaveTextContent("Needs a look:");
  expect(screen.getByTestId("now-updates-item")).toHaveTextContent(
    "Google: Security alert on your account",
  );
  expect(screen.getByTestId("now-updates-others")).toHaveTextContent(
    "Also in Notices: Plausible, Strava (+10 more, 34 routine)",
  );
});
