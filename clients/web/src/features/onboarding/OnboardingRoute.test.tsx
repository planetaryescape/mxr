/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { OnboardingRoute } from "./OnboardingRoute";
import type { AuthSession } from "@/features/accounts/api";

const router = vi.hoisted(() => ({
  navigate: vi.fn<(options: unknown) => Promise<void>>(),
}));

const api = vi.hoisted(() => ({
  startAuthSession:
    vi.fn<(account: unknown, reauth?: boolean) => Promise<{ session: AuthSession }>>(),
  fetchAuthSession: vi.fn<(id: string) => Promise<{ session: AuthSession }>>(),
  completeAuthSession: vi.fn<(id: string) => Promise<{ session: AuthSession }>>(),
  cancelAuthSession: vi.fn<(id: string) => Promise<unknown>>(),
  testAccount: vi.fn<(account: unknown) => Promise<unknown>>(),
  upsertAccount: vi.fn<(account: unknown) => Promise<unknown>>(),
}));

vi.mock("@tanstack/react-router", () => ({
  useNavigate: () => router.navigate,
}));

vi.mock("@/features/accounts/api", () => ({
  startAuthSession: api.startAuthSession,
  fetchAuthSession: api.fetchAuthSession,
  completeAuthSession: api.completeAuthSession,
  cancelAuthSession: api.cancelAuthSession,
  testAccount: api.testAccount,
  upsertAccount: api.upsertAccount,
  gmailAccountConfig: (email: string) => ({ key: `gmail-${email}`, sync: { type: "gmail" } }),
  outlookAccountConfig: (email: string) => ({
    key: `outlook-${email}`,
    sync: { type: "outlook_personal" },
  }),
  outlookWorkAccountConfig: (email: string) => ({
    key: `outlook-work-${email}`,
    sync: { type: "outlook_work" },
  }),
  imapAccountConfig: (input: {
    email: string;
    imapHost: string;
    smtpHost: string;
    imapUsername?: string;
    smtpUsername?: string;
    password?: string;
  }) => ({
    key: `imap-${input.email}`,
    imapHost: input.imapHost,
    smtpHost: input.smtpHost,
    imapUsername: input.imapUsername,
    smtpUsername: input.smtpUsername,
    password: input.password,
  }),
}));

vi.mock("sonner", () => ({
  toast: {
    success: vi.fn<(message?: unknown) => void>(),
    error: vi.fn<(message?: unknown) => void>(),
  },
}));

function renderOnboarding(children: ReactNode) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  return render(<QueryClientProvider client={queryClient}>{children}</QueryClientProvider>);
}

function session(overrides: Partial<AuthSession>): AuthSession {
  return {
    session_id: "sess-1",
    account_key: "work",
    flow: "installed",
    state: "waiting_for_user",
    ...overrides,
  };
}

async function reachAuthStep(
  provider: "gmail" | "outlook_work" | "outlook_personal",
  startSession: AuthSession,
) {
  api.startAuthSession.mockResolvedValue({ session: startSession });
  api.fetchAuthSession.mockResolvedValue({ session: startSession });
  renderOnboarding(<OnboardingRoute />);
  fireEvent.click(screen.getByRole("button", { name: /connect first account/i }));
  if (provider === "outlook_work") {
    fireEvent.click(screen.getByRole("radio", { name: /microsoft 365/i }));
  } else if (provider === "outlook_personal") {
    fireEvent.click(screen.getByRole("radio", { name: /outlook\.com/i }));
  }
  fireEvent.change(screen.getByPlaceholderText(/you@example\.com/i), {
    target: { value: `user@${provider}.com` },
  });
  fireEvent.click(screen.getByRole("button", { name: /^continue$/i }));
  await waitFor(() => expect(api.startAuthSession).toHaveBeenCalled());
}

describe("OnboardingRoute auth step", () => {
  beforeEach(() => {
    vi.stubGlobal("open", vi.fn<(...args: unknown[]) => unknown>());
  });
  afterEach(() => {
    vi.clearAllMocks();
    vi.unstubAllGlobals();
  });

  test("completing an authorized session advances and saves the account", async () => {
    api.completeAuthSession.mockResolvedValue({ session: session({ state: "authorized" }) });
    await reachAuthStep(
      "gmail",
      session({ state: "authorized", auth_url: "https://accounts.google.com/o/oauth2/v2/auth" }),
    );

    const complete = await screen.findByRole("button", { name: /^complete$/i });
    expect(complete).toBeEnabled();
    fireEvent.click(complete);

    await waitFor(() => expect(api.completeAuthSession).toHaveBeenCalledWith("sess-1"));
    expect(await screen.findByRole("button", { name: /open now/i })).toBeVisible();
    expect(screen.getByText(/waiting for the first sync to start/i)).toBeVisible();
    expect(screen.queryByText(/^ready$/i)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /open now/i }));
    await waitFor(() => expect(router.navigate).toHaveBeenCalledWith({ to: "/now" }));
  });

  test("Cancel cancels the daemon session and returns to provider choice", async () => {
    api.cancelAuthSession.mockResolvedValue(undefined);
    await reachAuthStep(
      "gmail",
      session({ auth_url: "https://accounts.google.com/o/oauth2/v2/auth" }),
    );

    fireEvent.click(screen.getByRole("button", { name: /^cancel$/i }));

    await waitFor(() => expect(api.cancelAuthSession).toHaveBeenCalledWith("sess-1"));
    expect(await screen.findByRole("heading", { name: /choose a provider/i })).toBeVisible();
  });

  test("Microsoft 365 starts an outlook_work session and shows a copyable device code", async () => {
    await reachAuthStep(
      "outlook_work",
      session({
        user_code: "ABCD-1234",
        verification_uri: "https://microsoft.com/devicelogin",
      }),
    );

    expect(api.startAuthSession).toHaveBeenCalledWith(
      expect.objectContaining({ sync: { type: "outlook_work" } }),
      undefined,
    );
    expect(await screen.findByText("ABCD-1234")).toBeVisible();
    expect(screen.getByRole("button", { name: /copy code/i })).toBeVisible();
  });

  test("failed OAuth completion stays on sign-in instead of advancing", async () => {
    api.completeAuthSession.mockResolvedValue({
      session: session({ state: "failed", error: "config write failed" }),
    });
    await reachAuthStep(
      "gmail",
      session({ state: "authorized", auth_url: "https://accounts.google.com/o/oauth2/v2/auth" }),
    );
    fireEvent.click(await screen.findByRole("button", { name: /^complete$/i }));
    await waitFor(() => expect(api.completeAuthSession).toHaveBeenCalledWith("sess-1"));
    expect(screen.queryByRole("button", { name: /open now/i })).toBeNull();
  });

  test("failed IMAP save stays on sign-in instead of advancing", async () => {
    api.testAccount.mockResolvedValue({ result: { ok: true, summary: "ok" } });
    api.upsertAccount.mockResolvedValue({ result: { ok: false, summary: "disk full" } });
    renderOnboarding(<OnboardingRoute />);
    fireEvent.click(screen.getByRole("button", { name: /connect first account/i }));
    fireEvent.click(screen.getByRole("radio", { name: /icloud mail/i }));
    fireEvent.change(screen.getByPlaceholderText(/you@example\.com/i), {
      target: { value: "jane@icloud.com" },
    });
    fireEvent.click(screen.getByRole("button", { name: /^continue$/i }));
    fireEvent.change(screen.getByLabelText(/app-specific password/i), {
      target: { value: "abcd-efgh-ijkl-mnop" },
    });
    fireEvent.click(screen.getByRole("button", { name: /test and save/i }));

    await waitFor(() => expect(api.upsertAccount).toHaveBeenCalled());
    expect(screen.queryByRole("button", { name: /open now/i })).toBeNull();
  });

  test("iCloud preset prefills Apple IMAP/SMTP servers, short IMAP username, and saves with an app password", async () => {
    api.testAccount.mockResolvedValue({ result: { ok: true, summary: "ok" } });
    api.upsertAccount.mockResolvedValue({ result: { ok: true, summary: "ok" } });
    renderOnboarding(<OnboardingRoute />);
    fireEvent.click(screen.getByRole("button", { name: /connect first account/i }));
    fireEvent.click(screen.getByRole("radio", { name: /icloud mail/i }));
    fireEvent.change(screen.getByPlaceholderText(/you@example\.com/i), {
      target: { value: "jane@icloud.com" },
    });
    fireEvent.click(screen.getByRole("button", { name: /^continue$/i }));

    fireEvent.change(screen.getByLabelText(/app-specific password/i), {
      target: { value: "abcd-efgh-ijkl-mnop" },
    });
    fireEvent.click(screen.getByRole("button", { name: /test and save/i }));

    await waitFor(() =>
      expect(api.testAccount).toHaveBeenCalledWith(
        expect.objectContaining({
          imapHost: "imap.mail.me.com",
          smtpHost: "smtp.mail.me.com",
          imapUsername: "jane",
          smtpUsername: "jane@icloud.com",
          password: "abcd-efgh-ijkl-mnop",
        }),
      ),
    );
    expect(await screen.findByRole("button", { name: /open now/i })).toBeVisible();
  });
});
