import { describe, expect, test } from "vitest";

import { modeOfPath } from "./ReaderModesLine";

describe("modeOfPath", () => {
  test("recognises every live mode route and its nested thread paths", () => {
    expect(modeOfPath("/messages")).toBe("messages");
    expect(modeOfPath("/messages/t-1")).toBe("messages");
    expect(modeOfPath("/todos")).toBe("todo");
    expect(modeOfPath("/todos/t-2")).toBe("todo");
    expect(modeOfPath("/notices")).toBe("updates");
    expect(modeOfPath("/notices/t-3")).toBe("updates");
    expect(modeOfPath("/newsletters")).toBe("reading");
    expect(modeOfPath("/newsletters/t-4")).toBe("reading");
    expect(modeOfPath("/records")).toBe("archive");
    expect(modeOfPath("/records/t-5")).toBe("archive");
  });

  test("returns null outside mode routes", () => {
    expect(modeOfPath("/now")).toBeNull();
    expect(modeOfPath("/m/inbox")).toBeNull();
    expect(modeOfPath("/arrivals")).toBeNull();
  });
});
