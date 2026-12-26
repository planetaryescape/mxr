import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Delivery } from "@/features/deliveries/api";
import { carrierName, deliveryDay } from "@/features/deliveries/describe";
import { ParcelsProvider } from "@/features/deliveries/useParcels";
import { formatTime } from "@/lib/format";

import { ParcelCard } from "./ParcelCard";

const apiFetchMock = vi.hoisted(() =>
  vi.fn<(path: string, init?: RequestInit) => Promise<unknown>>(),
);

vi.mock("@/api/client", async () => (await import("@/test/bridge")).mockBridge(apiFetchMock));

const writeText = vi.fn<(text: string) => Promise<void>>();

const local = (day: number, hour: number, minute = 0, second = 0) =>
  new Date(2026, 11, day, hour, minute, second).toISOString();

function parcel(changes: Partial<Delivery> = {}): Delivery {
  return {
    id: "d1",
    account_id: "account",
    merchant: "Northside Lamps",
    carrier: "royal_mail",
    tracking_number: "AB123456789GB",
    order_number: "48210",
    status: "out_for_delivery",
    eta_from: local(17, 14),
    eta_until: local(17, 16),
    items: [],
    confidence: 1,
    source: "heuristic",
    last_event_at: local(14, 9),
    created_at: local(14, 9),
    updated_at: local(14, 9),
    message_ids: ["m1", "m2"],
    ...changes,
  };
}

function open(messageId: string) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <ParcelsProvider>
        <ParcelCard messageId={messageId} />
      </ParcelsProvider>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  apiFetchMock.mockReset();
  writeText.mockReset().mockResolvedValue();
  vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("the parcel in an open email", () => {
  it("asks for parcels only once an email is open", async () => {
    apiFetchMock.mockResolvedValue({ deliveries: [parcel()] });
    const page = (openEmail: boolean) => (
      <QueryClientProvider client={client}>
        <ParcelsProvider>{openEmail ? <ParcelCard messageId="m1" /> : null}</ParcelsProvider>
      </QueryClientProvider>
    );
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const { rerender } = render(page(false));
    await client.invalidateQueries({ queryKey: ["deliveries"] });
    expect(apiFetchMock).not.toHaveBeenCalled();

    rerender(page(true));
    expect(await screen.findByRole("region", { name: "Parcel in this email" })).toBeVisible();

    rerender(page(false));
    apiFetchMock.mockResolvedValue({ deliveries: [parcel({ order_number: "777" })] });
    await client.invalidateQueries({ queryKey: ["deliveries"] });
    expect(apiFetchMock).toHaveBeenCalledTimes(1);

    rerender(page(true));
    expect(await screen.findByText("777")).toBeVisible();
  });

  it("shows the stage, the courier and the numbers in each email of the parcel", async () => {
    apiFetchMock.mockResolvedValue({ deliveries: [parcel()] });
    open("m2");
    const card = await screen.findByRole("region", {
      name: "Parcel in this email",
    });
    expect(card).toHaveTextContent("Northside Lamps · Royal Mail");
    expect(card).toHaveTextContent("Out for delivery");
    expect(card).toHaveTextContent("48210");
    expect(screen.queryByRole("link", { name: "Track" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Copy tracking number" }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith("AB123456789GB"));
  });

  it("links to the courier's page when there is one", async () => {
    apiFetchMock.mockResolvedValue({
      deliveries: [parcel({ tracking_url: "https://track.example/1" })],
    });
    open("m1");
    expect(await screen.findByRole("link", { name: "Track" })).toHaveAttribute(
      "href",
      "https://track.example/1",
    );
  });

  it("links to the courier's page when only a tracking link is known", async () => {
    apiFetchMock.mockResolvedValue({
      deliveries: [
        parcel({
          tracking_number: null,
          tracking_url: "https://track.example/2",
        }),
      ],
    });
    open("m1");
    expect(await screen.findByRole("link", { name: "Track" })).toHaveAttribute(
      "href",
      "https://track.example/2",
    );
    expect(screen.queryByRole("button", { name: "Copy tracking number" })).toBeNull();
  });

  it("names the courier once when the courier sent the email", async () => {
    apiFetchMock.mockResolvedValue({
      deliveries: [parcel({ merchant: "Evri", carrier: "evri" })],
    });
    open("m1");
    expect(await screen.findByText("Your parcel · Evri")).toBeVisible();
  });

  it("shows nothing in an email without a parcel", async () => {
    apiFetchMock.mockResolvedValue({ deliveries: [parcel()] });
    const { container } = open("other");
    await waitFor(() => expect(apiFetchMock).toHaveBeenCalled());
    expect(container).toBeEmptyDOMElement();
  });
});

describe("the words for the arrival", () => {
  const two = formatTime(new Date(local(17, 14)));
  const four = formatTime(new Date(local(17, 16)));

  it.each([
    [{}, new RegExp(`^Expected .*17.*, ${two} to ${four}$`)],
    [{ eta_from: null }, new RegExp(`^Expected .*17.*, by ${four}$`)],
    [{ eta_until: null }, new RegExp(`^Expected from .*17.*, ${two}$`)],
    [{ eta_from: null, eta_until: local(17, 23, 59, 59) }, /^Expected [^:]*17[^:]*$/],
    [
      { eta_from: local(17, 0), eta_until: local(19, 23, 59, 59) },
      /^Expected .*17.* to .*19[^:]*$/,
    ],
    [
      { eta_from: local(17, 14), eta_until: local(19, 23, 59, 59) },
      new RegExp(`^Expected from .*17.*, ${two} to .*19[^:]*$`),
    ],
    [{ delivered_at: local(16, 12) }, /^[^:]*16[^:]*$/],
  ])("%j", (changes, wanted) => {
    expect(deliveryDay(parcel(changes), new Date(local(16, 9)))).toMatch(wanted);
  });

  it("says that it is late from the day after, not before", () => {
    const sameNight = new Date(local(17, 23));
    expect(deliveryDay(parcel({}), sameNight)).toMatch(/^Expected /);
    expect(deliveryDay(parcel({}), new Date(local(18, 0)))).toMatch(/^Late: it was expected .*17/);
  });

  it("gives nothing when no day is known", () => {
    expect(deliveryDay(parcel({ eta_from: null, eta_until: null }))).toBeNull();
  });
});

it.each([
  ["royal_mail", "Royal Mail"],
  ["evri", "Evri"],
  ["dhl", "DHL"],
  ["nz_post", "NZ Post"],
  ["inpost", "InPost"],
])("writes the courier %s as %s", (carrier, name) => {
  expect(carrierName(carrier)).toBe(name);
});
