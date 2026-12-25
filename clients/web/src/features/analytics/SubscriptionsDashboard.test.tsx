import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { Toaster } from "@/components/ui/sonner";
import { TooltipProvider } from "@/components/ui/tooltip";
import { resetWorkspaceOwnerForTest } from "@/lib/workspaceOwner";

import { SubscriptionsDashboard } from "./SubscriptionsDashboard";

const workspace = { workspace_id: "workspace", recovery_generation: "generation" };

const weekly = {
  account_id: "acc-1",
  sender_name: "Weekly Digest",
  sender_email: "news@digest.example",
  message_count: 12,
  opened_count: 1,
  latest_message_id: "msg-9",
  latest_subject: "This week",
  latest_date: "2026-09-26T10:00:00Z",
};

beforeEach(() => {
  const items = new Map([["mxr.bridgeToken", "synthetic-test-token"]]);
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => items.get(key) ?? null,
    setItem: (key: string, value: string) => void items.set(key, value),
    removeItem: (key: string) => void items.delete(key),
  });
  resetWorkspaceOwnerForTest();
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function show() {
  const router = createRouter({
    routeTree: createRootRoute({ component: SubscriptionsDashboard }),
    history: createMemoryHistory({ initialEntries: ["/"] }),
  });
  render(
    <QueryClientProvider client={new QueryClient()}>
      <TooltipProvider>
        <RouterProvider router={router} />
        <Toaster />
      </TooltipProvider>
    </QueryClientProvider>,
  );
}

test("a sender that wants you to finish on its page gives you that page", async () => {
  const sent: unknown[] = [];
  vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
    if (url.includes("/admin/status")) return Response.json({ workspace });
    if (!url.includes("/actions/unsubscribe")) return Response.json({ subscriptions: [weekly] });
    sent.push(JSON.parse(String(init?.body)));
    return Response.json({ ok: true, open_url: "https://digest.example/stop" });
  });
  vi.stubGlobal("matchMedia", () => ({ matches: false, addEventListener: () => undefined }));
  const open = vi.spyOn(window, "open").mockReturnValue(null);
  show();

  fireEvent.click(await screen.findByRole("button", { name: "Unsubscribe from Weekly Digest" }));
  fireEvent.click(await screen.findByRole("button", { name: "Unsubscribe" }));

  fireEvent.click(await screen.findByRole("button", { name: "Open page" }));
  expect(open).toHaveBeenCalledWith("https://digest.example/stop", "_blank", "noopener,noreferrer");
  expect(sent).toEqual([{ message_id: "msg-9" }]);
  await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
});
