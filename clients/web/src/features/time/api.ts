import { mxr } from "@/api/client";
import type { components, operations } from "@/api/generated";
import { formatTime } from "@/lib/format";

type ResolveOperation = operations["mail_time_resolve"];

export type TimeResolution = components["schemas"]["TimeResolution"];
export type TimeChoice = components["schemas"]["TimeChoice"];
export type TimeResolveError = components["schemas"]["TimeResolveError"];
export type TimeSpan = components["schemas"]["TimeSpan"];

export type ResolvedTime = Extract<
  ResolveOperation["responses"][200]["content"]["application/json"],
  { kind: "ResolvedTime" }
>;

export function resolveTime(input: string, signal?: AbortSignal): Promise<ResolvedTime> {
  return mxr().get("/api/v1/mail/time/resolve", {
    params: { query: { input, time_zone: browserTimeZone() } },
    signal,
  });
}

export function browserTimeZone(): string {
  return Intl.DateTimeFormat().resolvedOptions().timeZone;
}

export function timeResolveQueryKey(input: string) {
  return ["time-resolve", input] as const;
}

export function defaultChoice(answer: ResolvedTime | undefined): TimeChoice | null {
  return answer?.resolution?.choices[0] ?? null;
}

export function describeChoice(choice: TimeChoice): string {
  return `${choice.date_label}, ${formatTime(new Date(choice.at))}`;
}
