import type { Page } from "@playwright/test";

export const KEY_TO_PAINT_P95_MS = Number(process.env.MXR_KEY_TO_PAINT_BUDGET_MS ?? 50);

export type PaintedChange =
  | "cursor-moves"
  | "row-leaves"
  | "star-toggles"
  | "thread-opens"
  | "lamp-moves";

const MAX_FRAMES = 60;

interface ProbeWindow {
  __keyToPaint: {
    samples: number[];
    misses: number;
    armed: { key: string; change: PaintedChange } | null;
  };
}

export async function installKeyToPaintProbe(page: Page): Promise<void> {
  await page.evaluate((maxFrames) => {
    const probe: ProbeWindow["__keyToPaint"] = { samples: [], misses: 0, armed: null };
    (window as unknown as ProbeWindow).__keyToPaint = probe;

    const list = () => document.querySelector("[data-testid='mailbox-list']");
    const activeRow = () => {
      const mailbox = list();
      const id = mailbox?.getAttribute("aria-activedescendant");
      const row = id ? document.getElementById(id) : null;
      return row?.matches('[role="option"]') && mailbox?.contains(row) ? row : null;
    };
    const starred = (row: Element) =>
      row.getAttribute("data-starred") === "true" ||
      (row.getAttribute("aria-label") ?? "").split(", ").includes("Starred.");
    const neighbors = (row: Element) => {
      const position = Number(row.getAttribute("aria-posinset"));
      const at = (index: number) =>
        list()?.querySelector(`[role="option"][aria-posinset="${index}"]`)?.id;
      return { next: at(position + 1), previous: at(position - 1) };
    };
    const visibility = { opacityProperty: true, visibilityProperty: true };
    const hasVisibleText = (root: Element) => {
      const walker = root.ownerDocument.createTreeWalker(root, NodeFilter.SHOW_TEXT);
      for (let node = walker.nextNode(); node; node = walker.nextNode()) {
        if (node.textContent?.trim() && node.parentElement?.checkVisibility(visibility))
          return true;
      }
      return false;
    };

    type Check = () => boolean;
    const watch = ({ change, key }: NonNullable<typeof probe.armed>): Check => {
      switch (change) {
        case "cursor-moves": {
          const row = activeRow();
          const adjacent = row && neighbors(row);
          const expected = key === "j" ? adjacent?.next : adjacent?.previous;
          return () => Boolean(expected && activeRow()?.id === expected);
        }
        case "row-leaves": {
          const row = activeRow();
          if (!row) return () => false;
          const { next, previous } = neighbors(row);
          const initialCount = Number(row.getAttribute("aria-setsize"));
          return () => {
            const focused = activeRow();
            return (
              focused !== null &&
              focused.id === (next ?? previous) &&
              Number(focused.getAttribute("aria-setsize")) === initialCount - 1 &&
              !document.getElementById(row.id)
            );
          };
        }
        case "star-toggles": {
          const row = activeRow();
          if (!row) return () => false;
          const before = starred(row);
          return () => {
            const focused = activeRow();
            return focused !== null && focused.id === row.id && starred(focused) !== before;
          };
        }
        case "lamp-moves": {
          const litId = () =>
            document
              .querySelector("[data-lit='true'] [data-row-id]")
              ?.getAttribute("data-row-id") ?? null;
          const before = litId();
          return () => {
            const now = litId();
            return now !== null && now !== before;
          };
        }
        case "thread-opens": {
          const row = activeRow();
          const prefix = "mail-row-thread-";
          if (!row?.id.startsWith(prefix) || document.querySelector("article[data-thread-id]"))
            return () => false;
          const threadId = row.id.slice(prefix.length);
          return () => {
            const article = document.querySelector(
              `article[data-thread-id="${CSS.escape(threadId)}"]`,
            );
            const text = article?.querySelector("[data-testid='message-text']");
            if (text && hasVisibleText(text)) return true;
            const frame = article?.querySelector<HTMLIFrameElement>(
              'iframe[title="HTML message body"]',
            );
            if (!frame?.checkVisibility(visibility)) return false;
            const content = frame.contentDocument;
            if (content?.body && hasVisibleText(content.body)) return true;
            return Array.from(content?.images ?? []).some(
              (image) => image.naturalWidth > 0 && image.checkVisibility(visibility),
            );
          };
        }
      }
    };

    window.addEventListener(
      "keydown",
      (event) => {
        const armed = probe.armed;
        if (!armed || event.key !== armed.key || event.repeat) return;
        const start = performance.now();
        const changed = watch(armed);
        let frames = 0;
        const onFrame = () => {
          frames += 1;
          if (changed()) {
            requestAnimationFrame(() => probe.samples.push(performance.now() - start));
          } else if (frames >= maxFrames) {
            probe.misses += 1;
          } else {
            requestAnimationFrame(onFrame);
          }
        };
        requestAnimationFrame(onFrame);
      },
      { capture: true },
    );
  }, MAX_FRAMES);
}

export interface MeasureOptions {
  change: PaintedChange;
  between?: () => Promise<void>;
}

export async function measureKey(
  page: Page,
  key: string,
  times: number,
  { change, between }: MeasureOptions,
): Promise<number[]> {
  if (!Number.isInteger(times) || times < 1) throw new Error("Expected at least one key press");
  await page.evaluate(
    ([armedKey, armedChange]) => {
      const probe = (window as unknown as ProbeWindow).__keyToPaint;
      probe.samples.length = 0;
      probe.misses = 0;
      probe.armed = { key: armedKey, change: armedChange };
    },
    [key, change] as const,
  );
  for (let press = 0; press < times; press += 1) {
    await page.keyboard.press(key);
    await page.waitForFunction((count) => {
      const probe = (window as unknown as ProbeWindow).__keyToPaint;
      return probe.samples.length + probe.misses >= count;
    }, press + 1);
    await between?.();
  }
  const { samples, misses } = await page.evaluate(() => {
    const probe = (window as unknown as ProbeWindow).__keyToPaint;
    probe.armed = null;
    return { samples: [...probe.samples], misses: probe.misses };
  });
  if (misses > 0) {
    throw new Error(`${key}: ${misses} of ${times} presses never painted "${change}"`);
  }
  if (samples.length !== times)
    throw new Error(`${key}: expected ${times} paints, got ${samples.length}`);
  return samples;
}

export function p95(samples: number[]): number {
  const sorted = samples.toSorted((a, b) => a - b);
  const percentile = sorted[Math.ceil(sorted.length * 0.95) - 1];
  if (
    percentile === undefined ||
    samples.some((sample) => !Number.isFinite(sample) || sample <= 0)
  ) {
    throw new Error("Expected positive key-to-paint samples");
  }
  return percentile;
}
