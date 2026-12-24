import { describe, expect, test } from "vitest";

import { explainConnectionError, operationFailure } from "./connectionErrors";

describe("operationFailure", () => {
  test("reports the failed steps instead of the generic summary", () => {
    expect(
      operationFailure({
        ok: false,
        summary: "Account 'imap-a' test failed.",
        sync: { ok: false, detail: "Authentication failed: LOGIN" },
        send: { ok: true, detail: "SMTP send ok" },
      }),
    ).toBe("Authentication failed: LOGIN");
  });

  test("uses the summary when no step explains the failure", () => {
    expect(operationFailure({ ok: false, summary: "disk full" })).toBe("disk full");
  });
});

describe("explainConnectionError", () => {
  test.each([
    ["Authentication failed: [AUTHENTICATIONFAILED] Invalid credentials", /app password/],
    ["SMTP transport error: permanent error (535): 5.7.8 not accepted", /app password/],
    ["Connection error: failed to lookup address information", /could not find the mail server/],
    ["Timeout: connect", /did not answer/],
    ["Connection error: Connection refused (os error 61)", /did not answer/],
    ["Connection error: invalid peer certificate: UnknownIssuer", /secure connection/],
    ["OAuth2 error: access_denied: AADSTS65001: consent required", /IT administrator/],
    ["Authorization declined by user", /not approved/],
    ["Device code expired — please run the command again", /took too long/],
    [
      "invalid_client: Unauthorized\n\nGoogle rejected the OAuth client. uses an http://localhost redirect",
      /Desktop app/,
    ],
    ["disk full", /details below/],
  ])("%s", (raw, expected) => {
    expect(explainConnectionError(raw)).toMatch(expected);
  });
});
