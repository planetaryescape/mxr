import { formatChord, getRegistry } from "@/lib/actions";

const nameOf = (id: string) => getRegistry().get(id)?.label ?? id;

const CLASH = /(?:web scope|TUI context) \S+: (.+?) is bound to (.+)$/;
const SHADOW = /(?:web scope|TUI context) \S+: (.+?) is also the start of (.+)$/;
const NAMES_SHOWN = 2;

interface Problem {
  about: string;
  clash?: { key: string; users: readonly string[] };
  text: string;
}

function read(problem: string, own: readonly string[]): Problem {
  const plain = problem.replace(/`([^`]+)`/g, (_, key: string) => formatChord(key));
  const [, id, why] = /^(?:\[actions\] )?([\w-]+\.[\w.-]+): (.+)$/s.exec(plain) ?? [];
  if (!id || !why) return { about: "", text: plain };
  const about = own.includes(id) ? "" : `${nameOf(id)}: `;
  const [, key, ids] = CLASH.exec(why) ?? [];
  if (key && ids) {
    const others = ids.split(", ").filter((other) => other !== id && !own.includes(other));
    return { about, clash: { key, users: others.map(nameOf) }, text: "" };
  }
  const [, short, long] = SHADOW.exec(why) ?? [];
  if (short && long)
    return { about, text: `${short} can't be used, because ${long} starts with it.` };
  return { about, text: why.replace(/^the /, "The ") };
}

function list(names: readonly string[]): string {
  const shown = names.length > NAMES_SHOWN + 1 ? names.slice(0, NAMES_SHOWN) : names;
  const rest = names.length - shown.length;
  return new Intl.ListFormat("en").format(rest > 0 ? [...shown, `${rest} more`] : shown);
}

export function plainProblems(
  problems: readonly string[],
  own: readonly string[] = [],
): readonly string[] {
  const clashes = new Map<string, Set<string>>();
  const sentences = problems.map((problem) => {
    const { about, clash, text } = read(problem, own);
    if (!clash) return () => `${about}${text}`;
    const start = `${about}${clash.key} is already used`;
    const users = clashes.get(start) ?? new Set();
    clashes.set(start, users);
    for (const user of clash.users) users.add(user);
    return () => (users.size > 0 ? `${start} by ${list([...users])}.` : `${start}.`);
  });
  return [...new Set(sentences.map((sentence) => sentence()))];
}
