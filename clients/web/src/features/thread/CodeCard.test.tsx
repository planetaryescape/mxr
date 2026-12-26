import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { CodeCard } from "./CodeCard";

const apiFetchMock = vi.hoisted(() =>
  vi.fn<(path: string, init?: RequestInit) => Promise<unknown>>(),
);

vi.mock("@/api/client", async () => (await import("@/test/bridge")).mockBridge(apiFetchMock));

const writeText = vi.fn<(text: string) => Promise<void>>();

const NOW = new Date("2026-12-14T10:00:00Z");
const ARRIVED = "2026-12-14T09:58:00Z";

function codeRow(code: string, expiresAt = "2026-12-14T10:08:00Z") {
  return {
    code,
    current: true,
    expires_at: expiresAt,
    received_at: ARRIVED,
    sender_name: "Northside",
    sender_host: "northside.example",
    sender_email: "login@northside.example",
    subject: "Sign in",
    account_id: "account",
    message_id: "m1",
    thread_id: "t1",
  };
}

function open(messageId = "m1", date = ARRIVED) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <CodeCard messageId={messageId} date={date} />
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.useFakeTimers({ now: NOW, toFake: ["Date"] });
  apiFetchMock.mockReset();
  writeText.mockReset().mockResolvedValue();
  vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe("the code in an open email", () => {
  it("shows the code and copies it exactly", async () => {
    apiFetchMock.mockResolvedValue({
      kind: "OneTimeCodes",
      codes: [codeRow("4ZK-RQ4")],
    });
    open();
    const card = await screen.findByRole("region", {
      name: "Code from this email",
    });
    expect(card).toHaveTextContent("4ZK-RQ4");
    expect(card).toHaveTextContent(/expires at/);
    fireEvent.click(screen.getByRole("button", { name: "Copy code" }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith("4ZK-RQ4"));
  });

  it("keeps a long code in one piece that can be selected", async () => {
    apiFetchMock.mockResolvedValue({
      kind: "OneTimeCodes",
      codes: [codeRow("drane-iorpa-glaes-aloa")],
    });
    open();
    expect(await screen.findByText("drane-iorpa-glaes-aloa")).toHaveClass("select-all");
  });

  it("says when the code has expired", async () => {
    apiFetchMock.mockResolvedValue({
      kind: "OneTimeCodes",
      codes: [codeRow("157392", "2026-12-14T09:59:00Z")],
    });
    open();
    expect(await screen.findByText(/expired at/)).toBeInTheDocument();
  });

  it("says that the code has expired while the email stays open", async () => {
    apiFetchMock.mockResolvedValue({
      kind: "OneTimeCodes",
      codes: [codeRow("157392")],
    });
    open();
    expect(await screen.findByText(/expires at/)).toBeInTheDocument();
    vi.setSystemTime(new Date("2026-12-14T10:08:01Z"));
    fireEvent(document, new Event("visibilitychange"));
    expect(await screen.findByText(/expired at/)).toBeInTheDocument();
  });

  it("shows nothing for an email that gives no code", async () => {
    apiFetchMock.mockResolvedValue({
      kind: "OneTimeCodes",
      codes: [codeRow("157392")],
    });
    const { container } = open("another");
    await waitFor(() => expect(apiFetchMock).toHaveBeenCalled());
    expect(container).toBeEmptyDOMElement();
  });

  it("does not ask about an email older than a day", () => {
    open("m1", "2026-12-12T09:58:00Z");
    expect(apiFetchMock).not.toHaveBeenCalled();
  });
});
