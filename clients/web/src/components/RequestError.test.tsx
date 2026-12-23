import { describe, expect, it } from "vitest";

import { BridgeRequestError, UnauthorizedError } from "@/api/client";
import { clearToken, setToken } from "@/lib/tokenStorage";
import { explainError } from "./RequestError";

describe("explainError", () => {
  it("sends a rejected token to settings, remote browser sessions to sign-in, and a protocol mismatch to an update", () => {
    clearToken();
    expect(explainError(new UnauthorizedError()).fix).toBe("token");
    setToken("browser-session");
    expect(explainError(new UnauthorizedError()).fix).toBe("sign-in");
    clearToken();
    const mismatch = explainError(
      new BridgeRequestError(426, "Update or restart mxr", "protocol_mismatch"),
    );
    expect(mismatch.heading).toBe("mxr needs updating");
    expect(mismatch.fix).toBe("update");
  });

  it("retries a timeout and a service error, and refuses a permission failure", () => {
    expect(explainError(new BridgeRequestError(504, "slow", "timeout")).fix).toBe("retry");
    const service = explainError(new BridgeRequestError(500, "boom", "internal"), "Messages");
    expect(service).toMatchObject({
      heading: "Couldn't load Messages",
      fix: "retry",
      generic: true,
    });
    const denied = explainError(new BridgeRequestError(403, "no", "policy"));
    expect(denied.fix).toBe("none");
    expect(denied.generic).toBe(false);
  });
});
