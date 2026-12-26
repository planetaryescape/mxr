import { formatChord, getRegistry } from "@/lib/actions";

const nameOf = (id: string) => getRegistry().get(id)?.label ?? id;

const CLASH = /(?:web scope|TUI context) \S+: (.+?) is bound to (.+)$/;
const SHADOW = /(?:web scope|TUI context) \S+: (.+?) is also the start of (.+)$/;

function plainReason(why: string, own: readonly string[]): string {
  const [, key, ids] = CLASH.exec(why) ?? [];
  if (key && ids) {
    const others = ids.split(", ").filter((id) => !own.includes(id));
    return `${key} is already used by ${others.map(nameOf).join(" and ")}.`;
  }
  const [, short, long] = SHADOW.exec(why) ?? [];
  if (short && long) return `${short} can't be used, because ${long} starts with it.`;
  return why.replace(/^the /, "The ");
}

export function plainProblem(problem: string, own: readonly string[] = []): string {
  const plain = problem.replace(/`([^`]+)`/g, (_, key: string) => formatChord(key));
  const [, id, why] = /^(?:\[actions\] )?([\w-]+\.[\w.-]+): (.+)$/s.exec(plain) ?? [];
  if (!id || !why) return plain;
  const reason = plainReason(why, [...own, id]);
  return own.includes(id) ? reason : `${nameOf(id)}: ${reason}`;
}

export function plainProblems(
  problems: readonly string[],
  own: readonly string[] = [],
): readonly string[] {
  return [...new Set(problems.map((problem) => plainProblem(problem, own)))];
}
