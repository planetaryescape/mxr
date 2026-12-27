/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { OnboardingRoute } from "./OnboardingRoute";
import type { AccountDiscovery, AuthSession } from "@/features/accounts/api";

const router = vi.hoisted(() => ({
  navigate: vi.fn<(options: unknown) => Promise<void>>(),
}));

const api = vi.hoisted(() => ({
  discoverAccountSettings: vi.fn<(email: string) => Promise<{ discovery: AccountDiscovery }>>(),
  startAuthSession:
    vi.fn<(account: unknown, reauth?: boolean) => Promise<{ session: AuthSession }>>(),
  fetchAuthSession: vi.fn<(id: string) => Promise<{ session: AuthSession }>>(),
  completeAuthSession: vi.fn<(id: string) => Promise<{ session: AuthSession }>>(),
  cancelAuthSession: vi.fn<(id: string) => Promise<unknown>>(),
  testAccount: vi.fn<(account: unknown) => Promise<unknown>>(),
  upsertAccount: vi.fn<(account: unknown) => Promise<unknown>>(),
}));

const apps = vi.hoisted(() => ({
  fetchCompanionApps: vi.fn<() => Promise<unknown>>(),
  installCompanionApp: vi.fn<(app: string) => Promise<unknown>>(),
}));

const open = vi.fn<(...args: unknown[]) => unknown>();

vi.mock("@tanstack/react-router", () => ({
  useNavigate: () => router.navigate,
}));

vi.mock("@/features/accounts/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/features/accounts/api")>()),
  ...api,
}));

vi.mock("@/features/apps/api", () => apps);

vi.mock("sonner", () => ({
  toast: {
    success: vi.fn<(message?: unknown) => void>(),
    error: vi.fn<(message?: unknown) => void>(),
  },
}));

const GOOGLE_URL = "https://accounts.google.com/o/oauth2/v2/auth";

function session(overrides: Partial<AuthSession>): AuthSession {
  return {
    session_id: "sess-1",
    account_key: "work",
    flow: "installed",
    state: "waiting_for_user",
    ...overrides,
  };
}

function serveSession(value: AuthSession) {
  api.startAuthSession.mockResolvedValue({ session: value });
  api.fetchAuthSession.mockResolvedValue({ session: value });
}

function submitEmail(email: string) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  render(
    <QueryClientProvider client={queryClient}>
      <OnboardingRoute />
    </QueryClientProvider>,
  );
  fireEvent.change(screen.getByLabelText(/email address/i), { target: { value: email } });
  fireEvent.click(screen.getByRole("button", { name: /^continue$/i }));
}

function enterWith(email: string, discovery: Partial<AccountDiscovery>) {
  api.discoverAccountSettings.mockResolvedValue({
    discovery: { provider: "unknown", source: "not_found", ...discovery },
  });
  submitEmail(email);
}

async function startGoogle() {
  enterWith("jane@gmail.com", { provider: "gmail", source: "known_domain" });
  fireEvent.click(await screen.findByRole("button", { name: /^sign in with google$/i }));
}

beforeEach(() => {
  vi.stubGlobal("open", open);
});
afterEach(() => {
  vi.resetAllMocks();
  vi.unstubAllGlobals();
});

describe("finding the provider", () => {
  test("a recognised address goes straight to sign-in", async () => {
    enterWith("jane@gmail.com", { provider: "gmail", source: "known_domain" });

    expect(await screen.findByRole("button", { name: /^sign in with google$/i })).toBeVisible();
    expect(api.discoverAccountSettings.mock.calls[0]?.[0]).toBe("jane@gmail.com");
    expect(screen.queryByRole("radiogroup", { name: "Provider" })).toBeNull();
    expect(api.startAuthSession).not.toHaveBeenCalled();
  });

  test.each([
    ["finds nothing", () => enterWith("jane@example.com", {})],
    [
      "fails",
      () => {
        api.discoverAccountSettings.mockRejectedValue(new Error("404"));
        submitEmail("jane@example.com");
      },
    ],
  ])("a lookup that %s falls back to choosing by hand", async (_name, enter) => {
    enter();

    expect(await screen.findByRole("radio", { name: /other email/i })).toBeChecked();
    expect(screen.getByText(/could not find the settings for jane@example\.com/i)).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: /^continue$/i }));
    expect(screen.getByLabelText(/imap host/i)).toBeVisible();
    expect(screen.getByLabelText(/imap username/i)).toHaveValue("jane@example.com");
  });

  test("a wrong guess can be changed", async () => {
    enterWith("jane@gmail.com", { provider: "gmail", source: "known_domain" });
    fireEvent.click(await screen.findByRole("button", { name: /choose a different provider/i }));
    fireEvent.click(screen.getByRole("radio", { name: /icloud mail/i }));
    fireEvent.click(screen.getByRole("button", { name: /^continue$/i }));

    expect(screen.getByLabelText(/app-specific password/i)).toBeVisible();
  });
});

describe("browser sign-in", () => {
  test("opens Google once and saves the account without another click", async () => {
    const waiting = session({ auth_url: GOOGLE_URL });
    api.startAuthSession.mockResolvedValue({ session: waiting });
    api.fetchAuthSession
      .mockResolvedValueOnce({ session: { ...waiting, poll_interval_secs: 0.01 } })
      .mockResolvedValueOnce({ session: { ...waiting, poll_interval_secs: 0.01 } })
      .mockResolvedValue({ session: { ...waiting, state: "authorized" } });
    api.completeAuthSession.mockResolvedValue({ session: session({ state: "authorized" }) });
    await startGoogle();

    fireEvent.click(await screen.findByRole("button", { name: /open now/i }));
    expect(open).toHaveBeenCalledTimes(1);
    expect(open).toHaveBeenCalledWith(GOOGLE_URL, "_blank", "noopener,noreferrer");
    expect(api.completeAuthSession).toHaveBeenCalledTimes(1);
    expect(api.completeAuthSession.mock.calls[0]?.[0]).toBe("sess-1");
    expect(router.navigate).toHaveBeenCalledWith({ to: "/now" });
  });

  test("a failed save explains itself and offers the sign-in again", async () => {
    serveSession(session({ state: "authorized" }));
    api.completeAuthSession.mockResolvedValue({
      session: session({ state: "failed", error: "config write failed" }),
    });
    await startGoogle();

    expect(await screen.findByRole("alert")).toHaveTextContent("config write failed");
    expect(screen.getByRole("button", { name: /^sign in with google$/i })).toBeEnabled();
    expect(screen.queryByRole("button", { name: /open now/i })).toBeNull();
  });

  test("Back cancels the daemon session", async () => {
    serveSession(session({ auth_url: GOOGLE_URL }));
    api.cancelAuthSession.mockResolvedValue(undefined);
    await startGoogle();
    await screen.findByRole("button", { name: /open gmail again/i });
    fireEvent.click(screen.getByRole("button", { name: /^back$/i }));

    expect(await screen.findByLabelText(/email address/i)).toHaveValue("jane@gmail.com");
    expect(api.cancelAuthSession.mock.calls[0]?.[0]).toBe("sess-1");
  });

  test("mxr's Google app and the user's own are offered side by side", async () => {
    enterWith("jane@gmail.com", { provider: "gmail", source: "known_domain" });

    const own = await screen.findByRole("radio", { name: /use your own google app/i });
    expect(own).toBeVisible();
    expect(screen.getByRole("radio", { name: /use mxr.s google app/i })).toBeChecked();
    expect(screen.queryByLabelText(/google client id/i)).not.toBeInTheDocument();

    fireEvent.click(own);
    expect(own).toBeChecked();
    expect(screen.getByLabelText(/google client id/i)).toBeVisible();
    expect(screen.getByLabelText(/google client secret/i)).toBeVisible();
  });

  test("own Google keys are sent and survive a rejected sign-in", async () => {
    serveSession(session({ state: "failed", error: "invalid_client: Unauthorized" }));
    enterWith("jane@gmail.com", { provider: "gmail", source: "known_domain" });
    fireEvent.click(await screen.findByRole("radio", { name: /use your own google app/i }));
    fireEvent.change(screen.getByLabelText(/google client id/i), {
      target: { value: "id.apps.googleusercontent.com" },
    });
    fireEvent.change(screen.getByLabelText(/google client secret/i), {
      target: { value: "secret" },
    });
    fireEvent.click(screen.getByRole("button", { name: /sign in with google/i }));

    expect(await screen.findByRole("alert")).toHaveTextContent(/did not accept the app keys/i);
    expect(api.startAuthSession).toHaveBeenCalledWith(
      expect.objectContaining({
        sync: expect.objectContaining({
          credential_source: "custom",
          client_id: "id.apps.googleusercontent.com",
          client_secret: "secret",
        }),
      }),
      true,
    );
    expect(screen.getByLabelText(/google client id/i)).toHaveValue("id.apps.googleusercontent.com");
  });

  test("a failed sign-in with mxr's app does not switch to keys typed before", async () => {
    serveSession(session({ state: "failed", error: "access_denied" }));
    enterWith("jane@gmail.com", { provider: "gmail", source: "known_domain" });
    fireEvent.click(await screen.findByRole("radio", { name: /use your own google app/i }));
    fireEvent.change(screen.getByLabelText(/google client id/i), { target: { value: "id" } });
    fireEvent.click(screen.getByRole("radio", { name: /use mxr.s google app/i }));
    fireEvent.click(screen.getByRole("button", { name: /sign in with google/i }));

    expect(await screen.findByRole("alert")).toBeVisible();
    expect(screen.getByRole("radio", { name: /use mxr.s google app/i })).toBeChecked();
  });

  test("a secret of only spaces does not start a sign-in", async () => {
    enterWith("jane@gmail.com", { provider: "gmail", source: "known_domain" });
    fireEvent.click(await screen.findByRole("radio", { name: /use your own google app/i }));
    fireEvent.change(screen.getByLabelText(/google client id/i), { target: { value: " id " } });
    fireEvent.change(screen.getByLabelText(/google client secret/i), { target: { value: "  " } });
    fireEvent.click(screen.getByRole("button", { name: /sign in with google/i }));

    expect(screen.getByLabelText(/google client id/i)).toHaveValue("id");
    expect(screen.getByLabelText(/google client secret/i)).toBeInvalid();
    expect(api.startAuthSession).not.toHaveBeenCalled();
  });

  test("Microsoft shows a code, and one button copies it and opens the page", async () => {
    const writeText = vi.fn<(text: string) => Promise<void>>().mockResolvedValue(undefined);
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
    serveSession(
      session({ user_code: "ABCD-1234", verification_uri: "https://microsoft.com/devicelogin" }),
    );
    enterWith("jane@firm.example", { provider: "outlook_work", source: "mail_server" });

    expect(await screen.findByText("ABCD-1234")).toBeVisible();
    expect(open).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: /copy code and open microsoft 365/i }));
    expect(writeText).toHaveBeenCalledWith("ABCD-1234");
    expect(open).toHaveBeenCalledWith(
      "https://microsoft.com/devicelogin",
      "_blank",
      "noopener,noreferrer",
    );
    expect(api.startAuthSession).toHaveBeenCalledTimes(1);
  });
});

describe("password sign-in", () => {
  const found: Partial<AccountDiscovery> = {
    provider: "imap",
    source: "provider_database",
    imap: { host: "imap.gmx.net", port: 993, tls_mode: "implicit", username: "jane@gmx.de" },
    smtp: { host: "mail.gmx.net", port: 587, tls_mode: "starttls", username: "jane@gmx.de" },
  };

  test("found servers need only a password", async () => {
    api.testAccount.mockResolvedValue({ result: { ok: true, summary: "ok" } });
    api.upsertAccount.mockResolvedValue({ result: { ok: true, summary: "ok" } });
    enterWith("jane@gmx.de", found);
    fireEvent.change(await screen.findByLabelText(/^password$/i), { target: { value: "pw" } });
    fireEvent.click(screen.getByRole("button", { name: /^connect$/i }));

    expect(await screen.findByRole("button", { name: /open now/i })).toBeVisible();
    expect(api.upsertAccount).toHaveBeenCalledWith(
      expect.objectContaining({
        sync: expect.objectContaining({ host: "imap.gmx.net", port: 993, tls_mode: "implicit" }),
        send: expect.objectContaining({ host: "mail.gmx.net", port: 587, tls_mode: "starttls" }),
      }),
    );
  });

  test("other mxr apps are offered only after the account works", async () => {
    api.testAccount.mockResolvedValue({ result: { ok: true, summary: "ok" } });
    api.upsertAccount.mockResolvedValue({ result: { ok: true, summary: "ok" } });
    apps.fetchCompanionApps.mockResolvedValue({
      computer: "studio",
      apps: [
        {
          id: "email_todos",
          name: "Email To-Dos",
          description: "Tasks from your email.",
          state: "not_installed",
          guide_url: "https://mxr.sh/guides/email-todos-app/",
        },
      ],
    });
    enterWith("jane@gmx.de", found);
    fireEvent.change(await screen.findByLabelText(/^password$/i), { target: { value: "pw" } });
    expect(apps.fetchCompanionApps).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: /^connect$/i }));

    expect(await screen.findByRole("button", { name: /install: email to-dos/i })).toBeVisible();
    expect(screen.getByRole("button", { name: /open now/i })).toBeEnabled();
    expect(apps.installCompanionApp).not.toHaveBeenCalled();
  });

  test("a changed port drops the security mode found for the old port", async () => {
    api.testAccount.mockResolvedValue({ result: { ok: false, summary: "no" } });
    enterWith("jane@gmx.de", found);
    fireEvent.change(await screen.findByLabelText(/^password$/i), { target: { value: "pw" } });
    fireEvent.change(screen.getByLabelText(/smtp port/i), { target: { value: "465" } });
    fireEvent.click(screen.getByRole("button", { name: /^connect$/i }));

    await waitFor(() => expect(api.testAccount).toHaveBeenCalled());
    expect(api.testAccount.mock.calls[0]?.[0]).toMatchObject({
      send: { port: 465, tls_mode: undefined },
    });
  });

  test("a rejected password is explained and nothing is saved", async () => {
    api.testAccount.mockResolvedValue({
      result: {
        ok: false,
        summary: "Account 'imap-jane@gmx.de' test failed.",
        sync: { ok: false, detail: "Authentication failed: [AUTHENTICATIONFAILED]" },
      },
    });
    enterWith("jane@gmx.de", found);
    fireEvent.change(await screen.findByLabelText(/^password$/i), { target: { value: "bad" } });
    fireEvent.click(screen.getByRole("button", { name: /^connect$/i }));

    expect(await screen.findByRole("alert")).toHaveTextContent(/did not accept this username/i);
    expect(api.upsertAccount).not.toHaveBeenCalled();
  });

  test("a failed save stays on sign-in", async () => {
    api.testAccount.mockResolvedValue({ result: { ok: true, summary: "ok" } });
    api.upsertAccount.mockResolvedValue({ result: { ok: false, summary: "disk full" } });
    enterWith("jane@gmx.de", found);
    fireEvent.change(await screen.findByLabelText(/^password$/i), { target: { value: "pw" } });
    fireEvent.click(screen.getByRole("button", { name: /^connect$/i }));

    expect(await screen.findByRole("alert")).toHaveTextContent("disk full");
    expect(screen.queryByRole("button", { name: /open now/i })).toBeNull();
  });

  test("iCloud chosen by hand fills Apple's servers and the short username", async () => {
    api.testAccount.mockResolvedValue({ result: { ok: true, summary: "ok" } });
    api.upsertAccount.mockResolvedValue({ result: { ok: true, summary: "ok" } });
    enterWith("jane@icloud.com", {});
    fireEvent.click(await screen.findByRole("radio", { name: /icloud mail/i }));
    fireEvent.click(screen.getByRole("button", { name: /^continue$/i }));
    fireEvent.change(screen.getByLabelText(/app-specific password/i), {
      target: { value: "abcd-efgh" },
    });
    fireEvent.click(screen.getByRole("button", { name: /^connect$/i }));

    await waitFor(() =>
      expect(api.upsertAccount).toHaveBeenCalledWith(
        expect.objectContaining({
          sync: expect.objectContaining({ host: "imap.mail.me.com", username: "jane" }),
          send: expect.objectContaining({ host: "smtp.mail.me.com", username: "jane@icloud.com" }),
        }),
      ),
    );
  });
});
