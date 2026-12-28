import { expect, test } from "vitest";

import { toastSpot, type Spot } from "./toastPlacement";

const view = { left: 56, width: 1024, height: 768, top: 60, bottom: 40 };
const row = (top: number, right = 1016) => ({ left: 64, right, top, bottom: top + 52 });
const corner: Spot = { corner: "bottom-left", lift: null };

test("a toast over the letter's controls moves up until it clears them", () => {
  const controls = { left: 288, right: 1008, top: 660, bottom: 752 };
  expect(toastSpot("bottom-left", { row: null, controls }, view)).toEqual({ ...corner, lift: 120 });
});

test("a toast beside the letter, or with nothing to keep clear, stays in its corner", () => {
  const beside = { left: 720, right: 1424, top: 792, bottom: 884 };
  expect(
    toastSpot(
      "bottom-left",
      { row: null, controls: beside },
      { ...view, width: 1440, height: 900 },
    ),
  ).toEqual(corner);
  expect(toastSpot("bottom-left", { row: null, controls: null }, view)).toEqual(corner);
});

test("the selected row stays readable wherever it is in a full-width list", () => {
  for (let top = 100; top <= 700; top += 20) {
    const { corner: at, lift } = toastSpot("bottom-left", { row: row(top), controls: null }, view);
    const bottom = view.height - (lift ?? view.bottom);
    expect(at).toBe("bottom-left");
    expect(bottom <= top || bottom - 112 >= top + 52).toBe(true);
  }
});

test("a narrow list keeps the toast at the bottom, beside it", () => {
  expect(toastSpot("bottom-left", { row: row(690, 400), controls: null }, view)).toEqual({
    corner: "bottom-right",
    lift: null,
  });
});

test("a toast that is clear of the selected row does not move with it", () => {
  const lifted: Spot = { ...corner, lift: 90 };
  expect(toastSpot("bottom-left", { row: row(700), controls: null }, view, lifted)).toEqual(lifted);
  expect(toastSpot("bottom-left", { row: row(600), controls: null }, view, lifted)).not.toEqual(
    lifted,
  );
});

test("a short window puts the toast at the top when the bottom has no free place", () => {
  const short = { ...view, height: 240 };
  expect(toastSpot("bottom-left", { row: row(172), controls: null }, short).corner).toBe(
    "top-right",
  );
});

test("a toast on a phone stands above the tip instead of half over it", () => {
  const phone = { left: 0, width: 390, height: 844, top: 60, bottom: 72 };
  const tip = { left: 20, right: 370, top: 721, bottom: 791 };
  expect(toastSpot("bottom-left", { row: null, controls: null, tip }, phone)).toEqual({
    corner: "bottom-left",
    lift: 135,
  });
});

test("at 200% zoom (720x450) a toast moves to top-left to clear the letter body and compose header buttons", () => {
  const zoomed = { left: 0, width: 720, height: 450, top: 60, bottom: 40 };
  const controls = { left: 16, right: 704, top: 380, bottom: 434 };
  const editor = { left: 16, right: 704, top: 190, bottom: 380 };
  const header = { left: 560, right: 704, top: 56, bottom: 104 };
  expect(toastSpot("bottom-left", { row: null, controls, editor, header }, zoomed)).toEqual({
    corner: "top-left",
    lift: null,
  });
  expect(toastSpot("bottom-left", { row: null, controls, editor }, zoomed)).toEqual({
    corner: "top-left",
    lift: null,
  });
});
