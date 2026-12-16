import { describe, expect, test } from "vitest";

import { safeWebUrl } from "./safeUrl";

describe("safeWebUrl", () => {
  test("accepts http and https URLs", () => {
    expect(safeWebUrl("https://example.com/track?id=1")).toBe("https://example.com/track?id=1");
    expect(safeWebUrl("  http://localhost:8080/ok ")).toBe("http://localhost:8080/ok");
  });

  test("rejects javascript, data, file, mailto, and malformed URLs", () => {
    expect(safeWebUrl("javascript:alert(1)")).toBeNull();
    expect(safeWebUrl("JAVASCRIPT:alert(1)")).toBeNull();
    expect(safeWebUrl("data:text/html,<script>alert(1)</script>")).toBeNull();
    expect(safeWebUrl("file:///etc/passwd")).toBeNull();
    expect(safeWebUrl("mailto:user@example.com")).toBeNull();
    expect(safeWebUrl("not a url")).toBeNull();
    expect(safeWebUrl("")).toBeNull();
    expect(safeWebUrl(null)).toBeNull();
  });
});
