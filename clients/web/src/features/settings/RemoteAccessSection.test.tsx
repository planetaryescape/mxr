import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { RemoteAccessSection } from "./RemoteAccessSection";
import { clearToken, setToken } from "@/lib/tokenStorage";

function renderSection() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <RemoteAccessSection />
    </QueryClientProvider>,
  );
}

describe("RemoteAccessSection", () => {
  afterEach(() => {
    clearToken();
    vi.restoreAllMocks();
  });

  it("says how to manage devices when mxr is open on this computer", () => {
    setToken("local-token-fixture");
    renderSection();
    expect(screen.getByRole("link", { name: /web address/i })).toHaveAttribute(
      "href",
      expect.stringContaining("remote-mailbox"),
    );
  });

  it("renders passkeys, pending approvals, QR code, and triggers Signal API sync", async () => {
    setToken("browser-session");
    const signalSpy = vi.fn<() => Promise<void>>().mockResolvedValue(undefined);
    Object.defineProperty(window, "PublicKeyCredential", {
      configurable: true,
      value: {
        getClientCapabilities: vi.fn<() => Promise<Record<string, boolean>>>().mockResolvedValue({
          passkeyPlatformAuthenticator: true,
          conditionalGet: true,
        }),
        signalAllAcceptedCredentials: signalSpy,
      },
    });
    const fetchMock = vi.fn<(input: RequestInfo | URL) => Promise<Response>>(
      async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url.endsWith("/api/v1/remote/access/overview")) {
          return new Response(
            JSON.stringify({
              rp_id: "mxr.justlivin.life",
              user_id: "AQIDBAUGBwgJCgsMDQ4PEA",
              passkeys: [
                {
                  credential_id: "Y3JlZC0x",
                  user_id: "AQIDBAUGBwgJCgsMDQ4PEA",
                  name: "iCloud Keychain",
                  aaguid: "fbfc3007-154e-4ecc-8c0b-6e020557d7bd",
                  device_type: "multiDevice",
                  backed_up: true,
                  transports: ["internal", "hybrid"],
                  created_at: 1797450000,
                  last_used_at: 1797451000,
                },
              ],
              browser_approvals: [
                {
                  request_id: "req-browser-1",
                  code: "K7M9-P2W4",
                  device_name: "Safari on iPhone",
                  approved: false,
                  created_at: 1797452000,
                  expires_at: 1797452300,
                },
              ],
              device_pairings: [
                {
                  request_id: "req-cli-1",
                  name: "Hume CLI",
                  challenge: "abcdef1234567890",
                  capabilities: ["mail_read", "mail_triage"],
                  expires_at: 1797452600,
                  approved: false,
                  failed_attempts: 0,
                },
              ],
              clients: [
                {
                  client_id: "client-1",
                  name: "Hume",
                  capabilities: ["mail_read", "mail_send", "mail_triage", "mail_ai"],
                  created_at: 1797450000,
                  expires_at: 1805226000,
                  revoked_at: null,
                },
                {
                  client_id: "client-2",
                  name: "Hume iPhone",
                  capabilities: ["mail_read", "remote_admin"],
                  created_at: 1797450000,
                  expires_at: 1805226000,
                  revoked_at: null,
                },
              ],
            }),
            { status: 200, headers: { "Content-Type": "application/json" } },
          );
        }
        if (url.endsWith("/api/v1/remote/access/qr")) {
          return new Response(
            JSON.stringify({
              url: "https://mxr.justlivin.life/#mxr-ticket=" + "a".repeat(64),
              svg: "<svg xmlns='http://www.w3.org/2000/svg'></svg>",
              expires_at: Math.floor(Date.now() / 1000) + 120,
            }),
            { status: 200, headers: { "Content-Type": "application/json" } },
          );
        }
        return new Response(JSON.stringify({ ok: true }), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        });
      },
    );
    vi.stubGlobal("fetch", fetchMock);

    renderSection();

    expect(await screen.findByText("iCloud Keychain")).toBeInTheDocument();
    expect(screen.getByText("Safari on iPhone")).toBeInTheDocument();
    expect(screen.getByText("K7M9-P2W4")).toBeInTheDocument();
    expect(screen.getByText("Hume CLI")).toBeInTheDocument();
    expect(screen.getByText("Hume")).toBeInTheDocument();
    expect(screen.getByText(/Read, Manage devices/)).toBeInTheDocument();

    await waitFor(() => {
      expect(signalSpy).toHaveBeenCalledWith({
        rpId: "mxr.justlivin.life",
        userId: "AQIDBAUGBwgJCgsMDQ4PEA",
        allAcceptedCredentialIds: ["Y3JlZC0x"],
      });
    });

    fireEvent.click(screen.getByRole("button", { name: /show qr code/i }));
    expect(await screen.findByAltText("QR code to sign in to mxr")).toBeInTheDocument();
  });
});
