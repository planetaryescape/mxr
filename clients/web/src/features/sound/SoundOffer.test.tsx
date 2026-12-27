import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { chimeSettingsQuery, type ChimeSettings } from "./api";
import { SoundOffer } from "./SoundOffer";

const OFF: ChimeSettings = {
  enabled: false,
  volume: 0.5,
  new_mail: "bell",
  sent: "sent",
  archived: "archive",
  trashed: "thud",
  spam: "alert",
  snoozed: "pop",
  unsnoozed: "glass",
  reminder: "bell",
  error: "alert",
};
const saved = vi.fn<(body: string) => void>();

beforeEach(() => {
  localStorage.clear();
  localStorage.setItem("mxr.bridgeToken", "synthetic-test-token");
  saved.mockClear();
  vi.stubGlobal("fetch", async (_input: RequestInfo | URL, init?: RequestInit) => {
    saved(String(init?.body));
    return Response.json({ config: { ...OFF, enabled: true } });
  });
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

function show(settings: ChimeSettings) {
  const client = new QueryClient();
  client.setQueryData(chimeSettingsQuery.queryKey, settings);
  return render(
    <QueryClientProvider client={client}>
      <SoundOffer />
    </QueryClientProvider>,
  );
}

test("Turn on saves the setting and the offer goes away", async () => {
  show(OFF);
  fireEvent.click(screen.getByRole("button", { name: "Turn on" }));
  await vi.waitFor(() => expect(screen.queryByRole("group", { name: "Sound" })).toBeNull());
  expect(saved).toHaveBeenCalledWith(JSON.stringify({ enabled: true }));
});

test("No thanks is remembered and the sound is never offered again", () => {
  const first = show(OFF);
  fireEvent.click(screen.getByRole("button", { name: "No thanks" }));
  first.unmount();
  show(OFF);
  expect(screen.queryByRole("group", { name: "Sound" })).toBeNull();
  expect(saved).not.toHaveBeenCalled();
});

test("nothing is offered when the sound is already on", () => {
  show({ ...OFF, enabled: true });
  expect(screen.queryByRole("group", { name: "Sound" })).toBeNull();
});
