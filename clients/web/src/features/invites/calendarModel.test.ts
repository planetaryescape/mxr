import { describe, expect, it } from "vitest";

import {
  buildCalendarItems,
  buildMonthGrid,
  buildWeekDays,
  groupAgendaItems,
  itemsForDay,
} from "./calendarModel";
import type { CalDavEventData, CalendarEventData, CalendarInviteData } from "./api";

function makeCalDavEvent(overrides: Partial<CalDavEventData> = {}): CalDavEventData {
  return {
    uid: "zoho-1",
    href: "/caldav/events/zoho-1.ics",
    etag: '"e1"',
    title: "Dentist",
    starts_at_utc: Math.floor(Date.UTC(2026, 11, 29, 10, 0, 0) / 1000),
    ends_at_utc: Math.floor(Date.UTC(2026, 11, 29, 11, 0, 0) / 1000),
    starts_at_text: "20261229T100000Z",
    ends_at_text: "20261229T110000Z",
    all_day: false,
    ...overrides,
  };
}

function makeDetectedEvent(overrides: Partial<CalendarEventData> = {}): CalendarEventData {
  return {
    id: "ev-1",
    account_id: "acc-1",
    message_id: "msg-1",
    thread_id: "thr-1",
    source_kind: "classified",
    event_kind: "reservation",
    stage: "confirmed",
    title: "Train to London",
    starts_at_utc: Math.floor(Date.UTC(2026, 11, 30, 8, 30, 0) / 1000),
    ends_at_utc: Math.floor(Date.UTC(2026, 11, 30, 10, 0, 0) / 1000),
    starts_at_text: "2026-12-30T08:30:00Z",
    ends_at_text: "2026-12-30T10:00:00Z",
    all_day: false,
    needs_rsvp: false,
    confidence: 0.92,
    uid: "mail-ev-1",
    created_at: 1,
    updated_at: 1,
    ...overrides,
  };
}

function makeInvite(overrides: Partial<CalendarInviteData> = {}): CalendarInviteData {
  return {
    id: "inv-1",
    account_id: "acc-1",
    message_id: "msg-inv-1",
    thread_id: "thr-inv-1",
    metadata: {
      uid: "shared-uid-1",
      summary: "Architecture sync",
      starts_at: "20261229T140000Z",
      ends_at: "20261229T150000Z",
      starts_at_utc: "2026-12-29T14:00:00Z",
      ends_at_utc: "2026-12-29T15:00:00Z",
      all_day: false,
      viewer_partstat: "needs_action",
    },
    created_at: 1,
    updated_at: 1,
    ...overrides,
  };
}

describe("calendarModel", () => {
  it("merges CalDAV events with mail invites and deduplicates matching UIDs", () => {
    const items = buildCalendarItems({
      invites: [makeInvite()],
      detectedEvents: [makeDetectedEvent()],
      caldavEvents: [
        makeCalDavEvent(),
        makeCalDavEvent({
          uid: "shared-uid-1",
          href: "/caldav/events/shared.ics",
          title: "Architecture sync",
          location: "Room 4",
        }),
      ],
      caldavHost: "calendar.zoho.eu",
    });

    expect(items).toHaveLength(3);
    const invite = items.find((i) => i.source === "invite");
    expect(invite?.syncedToCalDav).toBe(true);
    expect(invite?.location).toBe("Room 4");
    expect(items.some((i) => i.source === "caldav" && i.title === "Dentist")).toBe(true);
    expect(items.some((i) => i.source === "detected" && i.title === "Train to London")).toBe(true);
  });

  it("preserves exact plain dates for all-day multi-day events without timezone drift", () => {
    const items = buildCalendarItems({
      invites: [],
      detectedEvents: [],
      caldavEvents: [
        makeCalDavEvent({
          uid: "holiday-1",
          title: "Conference",
          all_day: true,
          starts_at_text: "20270102",
          ends_at_text: "20270105",
          starts_at_utc: Math.floor(Date.UTC(2027, 0, 2, 0, 0, 0) / 1000),
          ends_at_utc: Math.floor(Date.UTC(2027, 0, 5, 0, 0, 0) / 1000),
        }),
      ],
      caldavHost: "calendar.zoho.eu",
    });

    expect(items[0]?.startDayKey).toBe("2027-01-02");
    expect(items[0]?.endDayKey).toBe("2027-01-04");
    expect(itemsForDay(items, "2027-01-01")).toHaveLength(0);
    expect(itemsForDay(items, "2027-01-02")).toHaveLength(1);
    expect(itemsForDay(items, "2027-01-04")).toHaveLength(1);
    expect(itemsForDay(items, "2027-01-05")).toHaveLength(0);
  });

  it("builds a Monday-first month grid and week strip", () => {
    const grid = buildMonthGrid(2026, 12, "2026-12-27");
    expect(grid.length).toBe(35);
    expect(grid[0]?.dayKey).toBe("2026-11-30");
    expect(grid.find((c) => c.dayKey === "2026-12-27")?.isToday).toBe(true);

    const week = buildWeekDays("2026-12-27", "2026-12-27");
    expect(week).toHaveLength(7);
    expect(week[0]?.dayKey).toBe("2026-12-21");
    expect(week[6]?.dayKey).toBe("2026-12-27");
  });

  it("groups agenda items chronologically and hides past events when requested", () => {
    const items = buildCalendarItems({
      invites: [],
      detectedEvents: [],
      caldavEvents: [
        makeCalDavEvent({
          uid: "past",
          title: "Old meeting",
          starts_at_text: "20261220",
          ends_at_text: "20261221",
          all_day: true,
        }),
        makeCalDavEvent({
          uid: "today",
          title: "Today standup",
          starts_at_text: "20261227",
          ends_at_text: "20261228",
          all_day: true,
        }),
        makeCalDavEvent({
          uid: "tomorrow",
          title: "Tomorrow call",
          starts_at_text: "20261228",
          ends_at_text: "20261229",
          all_day: true,
        }),
      ],
      caldavHost: "calendar.zoho.eu",
    });

    const upcoming = groupAgendaItems(items, "2026-12-27", false);
    expect(upcoming.map((g) => g.label)).toEqual(["Today", "Tomorrow"]);

    const all = groupAgendaItems(items, "2026-12-27", true);
    expect(all).toHaveLength(3);
  });

  it("updates date and cancellation from CalDAV without marking UID-only match as writeback-linked", () => {
    const items = buildCalendarItems({
      invites: [
        makeInvite({
          metadata: {
            uid: "move-1@example.com",
            summary: "Planning",
            starts_at: "20261229T100000Z",
            ends_at: "20261229T110000Z",
            starts_at_utc: "2026-12-29T10:00:00Z",
            ends_at_utc: "2026-12-29T11:00:00Z",
            all_day: false,
            rsvp_requested: true,
            is_update: false,
            attendees: [],
            warnings: [],
          },
        }),
      ],
      detectedEvents: [],
      caldavEvents: [
        makeCalDavEvent({
          uid: "move-1@example.com",
          href: "/caldav/me/events/move-1.ics",
          title: "Planning (Cancelled)",
          starts_at_utc: Math.floor(Date.UTC(2026, 11, 30, 10, 0, 0) / 1000),
          ends_at_utc: Math.floor(Date.UTC(2026, 11, 30, 11, 0, 0) / 1000),
          status: "CANCELLED",
        }),
      ],
      caldavHost: "calendar.zoho.eu",
    });

    expect(items).toHaveLength(1);
    expect(items[0]?.startDayKey).toBe("2026-12-30");
    expect(items[0]?.cancelled).toBe(true);
    expect(items[0]?.syncedToCalDav).toBe(true);
    expect(items[0]?.hasCalDavWritebackLink).toBe(false);
  });

  it("keeps distinct recurrence overrides separate from master events", () => {
    const items = buildCalendarItems({
      invites: [
        makeInvite({
          metadata: {
            uid: "series-1@example.com",
            recurrence_id: "20261228T090000Z",
            summary: "Weekly Sync (Special)",
            starts_at: "20261229T100000Z",
            starts_at_utc: "2026-12-29T10:00:00Z",
            all_day: false,
            rsvp_requested: true,
            is_update: false,
            attendees: [],
            warnings: [],
          },
        }),
      ],
      detectedEvents: [],
      caldavEvents: [
        makeCalDavEvent({
          uid: "series-1@example.com",
          href: "/caldav/me/events/series-1.ics",
          title: "Weekly Sync",
          starts_at_utc: Math.floor(Date.UTC(2026, 11, 21, 9, 0, 0) / 1000),
        }),
      ],
      caldavHost: "calendar.zoho.eu",
    });

    expect(items).toHaveLength(2);
  });
});
