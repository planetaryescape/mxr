import { afterEach, describe, expect, test, vi } from "vitest";

import {
  gmailAccountConfig,
  imapAccountConfig,
  outlookAccountConfig,
  outlookWorkAccountConfig,
  startAuthSession,
} from "./api";

const api = vi.hoisted(() => ({
  fetch: vi.fn<(path: string, opts?: unknown) => Promise<unknown>>(),
}));

vi.mock("@/api/client", async () => (await import("@/test/bridge")).mockBridge(api.fetch));

function startBody(): Record<string, unknown> {
  const call = api.fetch.mock.calls.at(-1);
  const opts = call?.[1] as { body?: Record<string, unknown> } | undefined;
  return opts?.body ?? {};
}

describe("new account configs", () => {
  test("a new account never asks to become the default sender", () => {
    const configs = [
      gmailAccountConfig("user@gmail.com"),
      outlookAccountConfig("user@outlook.com"),
      outlookWorkAccountConfig("user@firm.co.uk"),
      imapAccountConfig({
        name: "",
        email: "user@example.com",
        imapHost: "imap.example.com",
        imapPort: 993,
        imapMaxConnections: 4,
        smtpHost: "smtp.example.com",
        smtpPort: 587,
        username: "user@example.com",
        imapUsername: "",
        smtpUsername: "",
        password: "test",
        smtpPassword: "",
      }),
    ];

    expect(configs.map((config) => config.is_default)).toEqual([false, false, false, false]);
  });
});

describe("startAuthSession flow selection", () => {
  afterEach(() => vi.clearAllMocks());

  test("Gmail accounts use the loopback flow (auto), not device-code", async () => {
    api.fetch.mockResolvedValue({ session: { session_id: "s1", state: "starting" } });

    await startAuthSession(gmailAccountConfig("user@gmail.com"));

    expect(startBody().flow).toBe("auto");
  });

  test("Outlook personal and Microsoft 365 work accounts keep separate token refs and device-code flow", async () => {
    api.fetch.mockResolvedValue({ session: { session_id: "s2", state: "starting" } });

    const personal = outlookAccountConfig("user@firm.co.uk");
    await startAuthSession(personal);
    expect(startBody().flow).toBe("device");

    const work = outlookWorkAccountConfig("user@firm.co.uk");
    await startAuthSession(work);
    expect(startBody().flow).toBe("device");
    expect((work.sync as { type?: string; token_ref?: string }).type).toBe("outlook_work");
    expect((work.sync as { token_ref?: string }).token_ref).not.toBe(
      (personal.sync as { token_ref?: string }).token_ref,
    );
  });

  test("Custom Gmail OAuth client uses a distinct token_ref and separate IMAP/SMTP credentials pass through", () => {
    const bundled = gmailAccountConfig("user@gmail.com");
    const custom = gmailAccountConfig("user@gmail.com", {
      clientId: "12345.apps.googleusercontent.com",
      clientSecret: "secret-val",
    });
    const customSync = custom.sync as {
      credential_source?: string;
      client_id?: string;
      client_secret?: string | null;
      token_ref?: string;
    };
    const bundledRef = (bundled.sync as { token_ref?: string }).token_ref ?? "";
    const customRef = customSync.token_ref ?? "";
    expect(customSync.credential_source).toBe("custom");
    expect(customSync.client_id).toBe("12345.apps.googleusercontent.com");
    expect(customSync.client_secret).toBe("secret-val");
    expect(customRef).not.toBe(bundledRef);
    expect(bundledRef).not.toMatch(/[\\:*?"<>|/]/);
    expect(customRef).not.toMatch(/[\\:*?"<>|/]/);
    expect(
      (outlookWorkAccountConfig("o'neil@example.com").sync as { token_ref?: string }).token_ref,
    ).not.toBe(
      (outlookWorkAccountConfig("o_neil@example.com").sync as { token_ref?: string }).token_ref,
    );

    const icloud = imapAccountConfig({
      name: "jane@icloud.com",
      email: "jane@icloud.com",
      imapHost: "imap.mail.me.com",
      imapPort: 993,
      imapMaxConnections: 4,
      smtpHost: "smtp.mail.me.com",
      smtpPort: 587,
      username: "jane@icloud.com",
      imapUsername: "jane",
      smtpUsername: "jane@icloud.com",
      password: "app-password",
      smtpPassword: "smtp-app-password",
    });
    expect(
      icloud.sync as { username?: string; password?: string; password_ref?: string },
    ).toMatchObject({
      username: "jane",
      password: "app-password",
      password_ref: "imap:jane@icloud.com",
    });
    expect(
      icloud.send as { username?: string; password?: string; password_ref?: string },
    ).toMatchObject({
      username: "jane@icloud.com",
      password: "smtp-app-password",
      password_ref: "smtp:jane@icloud.com",
    });
  });
});
