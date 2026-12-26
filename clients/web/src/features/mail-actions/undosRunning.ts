interface RunningUndo {
  ids: ReadonlySet<string>;
  answered: Promise<void>;
  answer: () => void;
}

const running = new Map<string, RunningUndo>();

export function undoStarted(toastId: string, ids: readonly string[]): void {
  let answer!: () => void;
  const answered = new Promise<void>((resolve) => {
    answer = resolve;
  });
  running.set(toastId, { ids: new Set(ids), answered, answer });
}

export function undoAnswered(toastId: string): void {
  running.get(toastId)?.answer();
  running.delete(toastId);
}

export function undosOf(ids: readonly string[]): Promise<void[]> | undefined {
  const same = [...running.values()].filter((undo) => ids.some((id) => undo.ids.has(id)));
  return same.length > 0 ? Promise.all(same.map(({ answered }) => answered)) : undefined;
}
