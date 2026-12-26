import { describe, expect, test } from "vitest";

import {
  canLetGoSource,
  digestRows,
  firstStaying,
  selectableIds,
  letGoDetail,
  letGoQuestion,
  letGoRefusal,
  openableLink,
  trackLabel,
} from "./digestView";
import { digestFixture, lineFixture } from "./testing";

describe("the digest's layout", () => {
  test("Routine has no rows until opened, and its totals still count", () => {
    const digest = digestFixture();
    const collapsed = digestRows(digest, { routineOpen: false });
    expect(collapsed.rows.map((row) => row.section)).toEqual(["needs_a_look", "changed"]);
    expect(collapsed.rows.map((row) => row.index)).toEqual([0, 1]);
    expect(collapsed.routine).toEqual({ sources: 6, messages: 21 });

    const open = digestRows(digest, { routineOpen: true });
    expect(open.bySection.routine).toHaveLength(6);
    expect(open.routine).toEqual({ sources: 6, messages: 21 });
  });
});

test("the count drops as soon as a source is let go, before the daemon answers", () => {
  const digest = digestFixture();
  const gone = digest.routine[0]!;
  const before = digestRows(digest, { routineOpen: false }).shown;
  const { shown, routine } = digestRows(digest, {
    routineOpen: false,
    hidden: new Set([gone.id]),
  });
  expect(before).toEqual({ sources: digest.source_count, messages: digest.message_count });
  expect(shown).toEqual({
    sources: before.sources - 1,
    messages: before.messages - gone.count,
  });
  expect(routine.sources).toBe(digest.routine.length - 1);
});

test("a row that stands for more notices than it shows takes them all off the count", () => {
  const digest = digestFixture();
  const gone = digest.routine[0]!;
  const { shown } = digestRows(digest, {
    routineOpen: false,
    hidden: new Set([gone.id]),
    letGo: new Map([[gone.id, gone.count + 5]]),
  });
  expect(shown.messages).toBe(digest.message_count - gone.count - 5);
});

test("letting go of everything drops the count in one step, while the rows still fold", () => {
  const digest = digestFixture();
  const lines = [...digest.needs_a_look, ...digest.changed, ...digest.routine];
  const { shown, rows } = digestRows(digest, {
    routineOpen: false,
    leaving: new Set(lines.map(({ id }) => id)),
  });
  expect(shown.sources).toBe(digest.source_count - lines.length);
  expect(shown.messages).toBe(
    Math.max(0, digest.message_count - lines.reduce((sum, { count }) => sum + count, 0)),
  );
  expect(rows).not.toHaveLength(0);
});

describe("what a line offers", () => {
  test("a line that needs you never opens a link", () => {
    const link = { url: "https://myaccount.google.com/", domain: "google.com" };
    expect(openableLink(lineFixture({ link }))).toEqual(link);
    expect(openableLink(lineFixture({ link, signal: "needs_you" }))).toBeUndefined();
    expect(openableLink(lineFixture({ link, section: "needs_a_look" }))).toBeUndefined();
  });
});

test("letting go of one row of a source keeps its other row, and the source count", () => {
  const line = lineFixture({ source_key: "shop.example", count: 2 });
  const other = { ...line, id: "other", source_name: "Payroll" };
  const digest = digestFixture({ changed: [line, other], message_count: 25 });
  const { shown, rows } = digestRows(digest, { routineOpen: false, hidden: new Set([line.id]) });
  expect(shown).toEqual({ sources: digest.source_count, messages: 23 });
  expect(rows.map((row) => row.line.id)).toContain("other");
});

describe("a row's facts", () => {
  test("a parcel that stays says when it goes and how to end it now", () => {
    const parcel = lineFixture({
      tracker: {
        kind: "parcel",
        state: "x",
        state_label: "x",
        outcome: "progress",
        steps: [],
        step: 0,
      },
    });
    expect(canLetGoSource(parcel)).toBe(false);
    expect(letGoRefusal(parcel).description).toContain("dismiss it in Deliveries");
    expect(letGoRefusal(lineFixture({ message_ids: [] })).title).toBe("Nothing to let go of.");
  });

  test("a parcel's track says where it is and what comes next", () => {
    const steps = ["ordered", "shipped", "out for delivery", "delivered"];
    const parcel = (step: number | null | undefined) =>
      lineFixture({
        tracker: { kind: "parcel", state: "x", state_label: "x", outcome: "progress", steps, step },
      });
    expect(trackLabel(parcel(1))).toBe("Shipped · next: out for delivery");
    expect(trackLabel(parcel(0))).toBe("Ordered · next: shipped");
    expect(trackLabel(parcel(3))).toBeNull();
    expect(trackLabel(parcel(null))).toBeNull();
    expect(trackLabel(parcel(undefined))).toBeNull();
    expect(trackLabel(parcel(9))).toBeNull();
    expect(trackLabel(parcel(-1))).toBeNull();
    expect(trackLabel(parcel(1.5))).toBeNull();
    expect(trackLabel(lineFixture())).toBeNull();
  });
});

describe("the question before you let go", () => {
  const counts = { message_count: 75, source_count: 31, hidden_count: 1, in_todo_count: 3 };

  test("asks about what the page shows, and names the rest below", () => {
    expect(letGoQuestion(counts)).toBe("Let go of 74 notices from 31 sources?");
    expect(letGoDetail(counts)).toBe(
      "1 hidden notice will go too. 3 emails are also in Todos and will stay there. Mail that arrived after this digest stays. Undo puts it all back.",
    );
  });

  test("when every notice is hidden, says so once", () => {
    const hidden = { message_count: 2, source_count: 0, hidden_count: 2, in_todo_count: 0 };
    expect(letGoQuestion(hidden)).toBe("Let go of 2 hidden notices?");
    expect(letGoDetail(hidden)).toBe(
      "Mail that arrived after this digest stays. Undo puts it all back.",
    );
  });
});

test("a row that is leaving cannot be selected, so a quick second key takes the next one", () => {
  const { rows } = digestRows(digestFixture(), { routineOpen: true });
  const [first, ...others] = rows.map((row) => row.line.id);
  expect(selectableIds(rows, new Set([first!]))).toEqual(others);
  const last = rows.length - 1;
  const pick = (from: number, ...going: string[]) =>
    firstStaying(rows, from, (id) => going.includes(id))?.id;
  expect(pick(0)).toBe(first);
  expect(pick(0, first!)).toBe(others[0]);
  expect(pick(last, others.at(-1)!)).toBe(others.at(-2) ?? first);
  expect(pick(0, first!, ...others)).toBeUndefined();
});
