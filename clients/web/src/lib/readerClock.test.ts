import { describe, expect, it } from "vitest";

import { formatTimeIn } from "./format";
import { inReaderClock } from "./readerClock";

const times = [
  { text: "15:39", at: new Date(2026, 9, 8, 15, 39).toISOString() },
  { text: "08:00", at: new Date(2026, 9, 9, 8, 0).toISOString() },
];
const twelveHour = (clock: Date) => formatTimeIn("en-US", clock).replace(/\s/g, " ");

describe("inReaderClock", () => {
  it("writes every time the way the reader does", () => {
    expect(
      inReaderClock("Nothing new since 15:39. Next digest at 08:00 tomorrow.", times, twelveHour),
    ).toBe("Nothing new since 3:39 PM. Next digest at 8:00 AM tomorrow.");
  });

  it("writes a time that ends in a colon the way the reader does", () => {
    expect(inReaderClock("Since 15:39: 4 arrived.", times, twelveHour)).toBe(
      "Since 3:39 PM: 4 arrived.",
    );
  });

  it("leaves a time it knows nothing about, and text that only looks like one", () => {
    expect(inReaderClock("Run 15:39:12 failed at 11:20", times, twelveHour)).toBe(
      "Run 15:39:12 failed at 11:20",
    );
  });

  it("keeps the hour that belongs to the day in the sentence when the reader is elsewhere", () => {
    const abroad = [{ text: "21:40", at: new Date(2026, 11, 29, 5, 40).toISOString() }];
    expect(inReaderClock("Mon 28 Dec 2026 21:40", abroad, twelveHour)).toBe(
      "Mon 28 Dec 2026 9:40 PM",
    );
  });

  it("keeps the sentence of a daemon that sends no times", () => {
    expect(inReaderClock("In the 15:39 digest.", undefined, twelveHour)).toBe(
      "In the 15:39 digest.",
    );
  });
});
