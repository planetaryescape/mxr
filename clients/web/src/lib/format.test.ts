import { describe, expect, test } from "vitest";

import {
  formatCalendarDay,
  formatClock,
  formatDate,
  formatDay,
  formatDayTime,
  formatReceived,
  formatTime,
  formatTimeIn,
  formatWhen,
} from "./format";

process.env.TZ = "Europe/London";

const NOW = new Date(2026, 8, 26, 15, 0, 0);
const at = (...parts: [number, number, number, number?, number?, number?]) => new Date(...parts);
const weekday = (date: Date) => date.toLocaleDateString(undefined, { weekday: "short" });
const dayMonth = (date: Date) =>
  new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric" }).format(date);
const fullDate = (date: Date) =>
  new Intl.DateTimeFormat(undefined, { year: "numeric", month: "short", day: "numeric" }).format(
    date,
  );

describe("formatWhen: one wording for an age, on every surface", () => {
  test("minutes this hour, then the time of day", () => {
    expect(formatWhen(at(2026, 8, 26, 14, 59, 0), NOW)).toBe("1m");
    expect(formatWhen(at(2026, 8, 26, 14, 0, 1), NOW)).toBe("59m");
    const hourAgo = at(2026, 8, 26, 14, 0, 0);
    expect(formatWhen(hourAgo, NOW)).toBe(formatTime(hourAgo));
    const morning = at(2026, 8, 26, 0, 5);
    expect(formatWhen(morning, NOW)).toBe(formatTime(morning));
  });

  test("yesterday by calendar day, not by 24 hours", () => {
    expect(formatWhen(at(2026, 8, 25, 23, 59), NOW)).toBe("Yesterday");
    expect(formatWhen(at(2026, 8, 25, 0, 1), NOW)).toBe("Yesterday");
  });

  test("the weekday within the week, then the date", () => {
    const monday = at(2026, 8, 21, 9);
    expect(formatWhen(monday, NOW)).toBe(weekday(monday));
    const sixDays = at(2026, 8, 20, 9);
    expect(formatWhen(sixDays, NOW)).toBe(weekday(sixDays));
    const aWeek = at(2026, 8, 19, 9);
    expect(formatWhen(aWeek, NOW)).toBe(dayMonth(aWeek));
    const january = at(2026, 0, 2, 9);
    expect(formatWhen(january, NOW)).toBe(dayMonth(january));
  });

  test("future-dated: time today, tomorrow, the weekday, then the date", () => {
    const tonight = at(2026, 8, 26, 21);
    expect(formatWhen(tonight, NOW)).toBe(formatTime(tonight));
    expect(formatWhen(at(2026, 8, 27, 9), NOW)).toBe("Tomorrow");
    const thursday = at(2026, 9, 1, 9);
    expect(formatWhen(thursday, NOW)).toBe(weekday(thursday));
    const later = at(2026, 9, 20, 9);
    expect(formatWhen(later, NOW)).toBe(dayMonth(later));
    const nextYear = at(2027, 0, 4, 9);
    expect(formatWhen(nextYear, NOW)).toBe(fullDate(nextYear));
  });
});

const receivedDay = (date: Date) =>
  new Intl.DateTimeFormat(undefined, { weekday: "short", day: "numeric", month: "short" }).format(
    date,
  );
const receivedDayYear = (date: Date) =>
  new Intl.DateTimeFormat(undefined, {
    weekday: "short",
    day: "numeric",
    month: "short",
    year: "numeric",
  }).format(date);

describe("formatReceived: when an open email arrived, always in plain sight", () => {
  test("an email that has arrived is never in the future", () => {
    const soon = new Date(NOW.getTime() + 20_000);
    expect(formatReceived(soon, NOW)).toBe(`Today, ${formatTime(soon)} · just now`);
    const wrongClock = new Date(NOW.getTime() + 2 * 3_600_000);
    expect(formatReceived(wrongClock, NOW)).toBe(`Today, ${formatTime(wrongClock)}`);
  });
  test("today shows the time and how long ago", () => {
    const earlier = at(2026, 8, 26, 12, 2);
    expect(formatReceived(earlier, NOW)).toBe(`Today, ${formatTime(earlier)} · 3 hours ago`);
    const twelveMinutes = at(2026, 8, 26, 14, 48);
    expect(formatReceived(twelveMinutes, NOW)).toBe(
      `Today, ${formatTime(twelveMinutes)} · 12 minutes ago`,
    );
  });

  test("midnight belongs to the day it starts", () => {
    const midnight = at(2026, 8, 26, 0, 0, 0);
    expect(formatReceived(midnight, NOW)).toBe(`Today, ${formatTime(midnight)} · 15 hours ago`);
    const lastSecondYesterday = at(2026, 8, 25, 23, 59, 59);
    expect(formatReceived(lastSecondYesterday, NOW)).toBe(
      `${receivedDay(lastSecondYesterday)}, ${formatTime(lastSecondYesterday)}`,
    );
  });

  test("this year shows the weekday, day, month and time, with no year", () => {
    const tuesday = at(2026, 9, 20, 14, 2);
    expect(formatReceived(tuesday, NOW)).toBe(`${receivedDay(tuesday)}, ${formatTime(tuesday)}`);
    expect(formatReceived(tuesday, NOW)).not.toMatch(/2026/);
  });

  test("another year adds the year", () => {
    const lastYear = at(2025, 9, 21, 14, 2);
    expect(formatReceived(lastYear, NOW)).toBe(
      `${receivedDayYear(lastYear)}, ${formatTime(lastYear)}`,
    );
  });

  test("the year boundary: 31 Dec last year is not this year", () => {
    const newYearsEve = at(2025, 11, 31, 23, 30);
    const newYearsDay = at(2026, 0, 1, 0, 5);
    const now = at(2026, 0, 1, 9, 0);
    expect(formatReceived(newYearsEve, now)).toBe(
      `${receivedDayYear(newYearsEve)}, ${formatTime(newYearsEve)}`,
    );
    expect(formatReceived(newYearsDay, now)).toBe(
      `Today, ${formatTime(newYearsDay)} · 9 hours ago`,
    );
  });
});

describe("formatTime: hours padded in 24-hour locales, bare in 12-hour ones", () => {
  const eight = new Date(2026, 9, 1, 0, 8);
  const afternoon = new Date(2026, 9, 1, 13, 8);

  test("en-GB is 24-hour: 00:08 and 13:08", () => {
    expect(formatTimeIn("en-GB", eight)).toBe("00:08");
    expect(formatTimeIn("en-GB", afternoon)).toBe("13:08");
  });

  test("en-US is 12-hour: 12:08 AM and 1:08 PM", () => {
    expect(formatTimeIn("en-US", eight)).toMatch(/^12:08\sAM$/);
    expect(formatTimeIn("en-US", afternoon)).toMatch(/^1:08\sPM$/);
  });
});

describe("dates on pages", () => {
  test("a day shows its year only when it isn't this year", () => {
    const thisYear = at(2026, 2, 3, 9);
    const lastYear = at(2025, 2, 3, 9);
    expect(formatDay(thisYear, NOW)).not.toContain("2026");
    expect(formatDay(lastYear, NOW)).toContain("2025");
    expect(formatDate(thisYear)).toBe(fullDate(thisYear));
  });

  test("a day and time uses the same clock as every other time", () => {
    const evening = at(2026, 2, 3, 21, 5);
    expect(formatDayTime(evening, NOW)).toBe(`${formatDay(evening, NOW)}, ${formatTime(evening)}`);
  });

  test("a missing or broken date shows nothing", () => {
    expect([formatDate(null), formatDay("soon"), formatDayTime(undefined)]).toEqual(["", "", ""]);
  });

  test("a clock time names the weekday only on another day", () => {
    const today = at(2026, 8, 26, 9, 30);
    const tomorrow = at(2026, 8, 27, 9, 30);
    expect(formatClock(today, NOW)).toBe(formatTime(today));
    expect(formatClock(tomorrow, NOW)).toBe(`${weekday(tomorrow)} ${formatTime(tomorrow)}`);
  });

  test("a calendar day gains its year outside this year", () => {
    const lastYear = at(2025, 2, 3);
    expect(formatCalendarDay(at(2026, 2, 3), NOW)).toBe(dayMonth(at(2026, 2, 3)));
    expect(formatCalendarDay(lastYear, NOW)).toBe(fullDate(lastYear));
  });
});
