import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import { expect, test, vi } from "vitest";

import type { SubscriptionSummary } from "./api";
import { SubscriptionsDashboard } from "./SubscriptionsDashboard";

const fetchSubscriptions = vi.hoisted(() => vi.fn<() => Promise<unknown>>());
vi.mock("./api", async (original) => ({
  ...(await original<typeof import("./api")>()),
  fetchSubscriptions,
}));
vi.mock("@tanstack/react-router", async (original) => ({
  ...(await original<typeof import("@tanstack/react-router")>()),
  useNavigate: () => () => undefined,
}));

const sender = (name: string, message_count: number, opened_count: number) =>
  ({
    account_id: "work",
    sender_name: name,
    sender_email: `${name}@example.com`,
    message_count,
    opened_count,
    latest_subject: `News from ${name}`,
    latest_date: "2026-12-24T09:00:00Z",
  }) as SubscriptionSummary;

function show(...subscriptions: SubscriptionSummary[]) {
  fetchSubscriptions.mockResolvedValue({ subscriptions });
  render(
    <QueryClientProvider client={new QueryClient()}>
      <SubscriptionsDashboard />
    </QueryClientProvider>,
  );
}

test("mail nobody opened is said once, and each row gives its own numbers", async () => {
  show(sender("alpha", 11, 0), sender("beta", 3, 2));
  expect(await screen.findByText("11 emails · News from alpha")).toBeVisible();
  expect(screen.getByText("3 emails, 2 opened · News from beta")).toBeVisible();
  expect(screen.getByText("2 senders. You have not opened mail from 1 of them.")).toBeVisible();
});

test("a list with no opened mail says so", async () => {
  show(sender("alpha", 1, 0), sender("beta", 3, 0));
  expect(
    await screen.findByText("2 senders. You have not opened mail from any of them."),
  ).toBeVisible();
});
