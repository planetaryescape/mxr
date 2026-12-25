import { beforeEach, expect, test, vi } from "vitest";

import { formatTime } from "@/lib/format";
import { fetchSnoozePresets } from "./api";

beforeEach(() => {
  localStorage.setItem("mxr.bridgeToken", "test-token");
});

test("a snooze time is shown in the reader's own clock", async () => {
  vi.stubGlobal("fetch", async () =>
    Response.json({
      presets: [
        {
          id: "tonight",
          label: "Tonight",
          description: "Friday 25 December, 18:30",
          wakeAt: "2026-12-25T17:30:00Z",
        },
      ],
    }),
  );

  const { presets } = await fetchSnoozePresets("Europe/Berlin");

  expect(presets[0]?.description).toBe(
    `Friday 25 December, ${formatTime(new Date(2026, 11, 25, 18, 30))}`,
  );
});
