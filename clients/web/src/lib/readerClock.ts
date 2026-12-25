import { formatTime } from "./format";

export interface ClockTime {
  text: string;
  at: string;
}

export function inReaderClock(
  sentence: string,
  times: readonly ClockTime[] | null | undefined,
  format: (clock: Date) => string = formatTime,
): string {
  if (!times?.length) return sentence;
  const known = new Set(times.map((time) => time.text));
  return sentence.replace(/(?<![\d:])(\d{2}):(\d{2})(?![\d:])/g, (clock, hour, minute) =>
    known.has(clock) ? format(new Date(2000, 0, 1, Number(hour), Number(minute))) : clock,
  );
}
