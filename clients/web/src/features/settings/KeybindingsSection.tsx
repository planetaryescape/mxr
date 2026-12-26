import { useMutation, useQueries } from "@tanstack/react-query";
import { Pencil } from "lucide-react";
import { Fragment, useEffect, useMemo, useState } from "react";
import { toast } from "sonner";

import { SettingGroup, SettingRow, ToggleSetting } from "./settingsParts";
import { KeyChip } from "@/components/KeyChip";
import { Alert } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  buildActionContext,
  chordsOf,
  formatChord,
  getRegistry,
  shortcutSections,
  type ShortcutHint,
  type ShortcutSection,
} from "@/lib/actions";
import { NewMessageShortcutRow } from "@/features/desktop/NewMessageShortcutRow";
import type { Action } from "@/lib/actions/types";
import { applyServedKeymap } from "@/lib/actions/servedKeymap";
import { refuseWhileDaemonDown } from "@/lib/daemonAvailability";
import { isComposingKey } from "@/lib/keys/composition";
import { cn } from "@/lib/utils";
import { isCharacterKey, useKeymapStore } from "@/state/keymapStore";

import { updateKeys, type KeysChange, type KeysUpdate } from "./keysApi";
import { plainProblems } from "./plainProblem";

const CHECK_DELAY_MS = 300;

export function parseKeyList(text: string): string[] {
  return text
    .split(",")
    .map((key) => key.trim().replace(/\s+/g, " "))
    .filter((key) => key.length > 0);
}

type HintRow = [ShortcutHint, ...ShortcutHint[]];

function byLabel(hints: readonly ShortcutHint[]): HintRow[] {
  const rows = new Map<string, HintRow>();
  for (const hint of hints) {
    const row = rows.get(hint.label);
    if (row) row.push(hint);
    else rows.set(hint.label, [hint]);
  }
  return [...rows.values()];
}

function useSaved(onSaved: (update: KeysUpdate) => void) {
  return useMutation({
    mutationFn: async ([first, ...others]: readonly [KeysChange, ...KeysChange[]]) => {
      const update = await updateKeys(first, false);
      return others.reduce(async (earlier, change) => {
        const last = await earlier;
        if (!last.saved) return last;
        applyServedKeymap(last.keymap);
        return updateKeys(change, false);
      }, Promise.resolve(update));
    },
    onSuccess: (update) => {
      if (!update.saved) return;
      applyServedKeymap(update.keymap);
      onSaved(update);
    },
    onError: (error) => toast.error("Couldn't save your shortcuts", { description: String(error) }),
  });
}

export function KeybindingsSection() {
  const singleKeys = useKeymapStore((state) => state.singleKeys);
  const remapped = useKeymapStore((state) => state.remapped);
  const problems = useKeymapStore((state) => state.problems);
  useKeymapStore((state) => state.version);
  const [editing, setEditing] = useState<string | null>(null);
  const closeEditor = (row: string) => {
    setEditing(null);
    requestAnimationFrame(() =>
      document.querySelector<HTMLElement>(`[data-keys-editor="${CSS.escape(row)}"]`)?.focus(),
    );
  };
  const keylessHints: ShortcutHint[] = remapped.flatMap((id) => {
    const action = getRegistry().get(id);
    return action && chordsOf(action).length === 0
      ? [
          {
            id,
            keys: [],
            label: action.label,
            shortLabel: action.shortLabel ?? action.label,
            live: true,
          },
        ]
      : [];
  });
  const keySections: ShortcutSection[] = [
    ...(keylessHints.length > 0
      ? [{ id: "keyless", title: "Without a shortcut", hints: keylessHints }]
      : []),
    ...shortcutSections(
      buildActionContext({
        path: "/settings/keybindings",
        activePane: "mailbox",
        scopeStack: [],
        selectionCount: 0,
        accountCount: 0,
        openThreadId: null,
      }),
    ),
  ];
  const toggle = useSaved((update) =>
    toast.success(
      update.keymap.single_keys ? "Single-key shortcuts are on" : "Single-key shortcuts are off",
      { description: "The terminal app uses this the next time it starts." },
    ),
  );

  return (
    <div>
      <ToggleSetting
        id="single-keys"
        label="Single-key shortcuts"
        description="Shortcuts that are one letter, such as e. Turn them off if you use speech input or press keys by accident. ⌘K, Esc, Enter and the arrows keep working."
        checked={singleKeys}
        onChange={(on) => {
          if (refuseWhileDaemonDown("change keys")) return;
          toggle.mutate([{ kind: "single_keys", on }]);
        }}
      />
      <NewMessageShortcutRow />
      <SettingRow
        label="Change a shortcut"
        description="Use the pencil beside it. The change applies here and in the terminal app. Press ? on any page to see the shortcuts that work there."
      />
      {problems.length > 0 ? (
        <Alert variant="warning" className="mt-4">
          <p className="type-body font-medium">mxr can't use some of your shortcuts</p>
          <ul className="type-meta mt-1 list-disc pl-4">
            {plainProblems(problems).map((problem) => (
              <li key={problem}>{problem}</li>
            ))}
          </ul>
        </Alert>
      ) : null}
      <div className="mt-8">
        {keySections.map((section) => (
          <SettingGroup key={section.id} label={section.title}>
            <ul className="divide-y divide-rule-soft">
              {byLabel(section.hints).map(([hint, ...others]) => {
                const actions = [hint, ...others].flatMap(({ id }) => getRegistry().get(id) ?? []);
                const chords = [
                  ...new Set(actions.flatMap((action) => chordsOf(action).slice(0, 2))),
                ];
                const changed = actions.some(({ id }) => remapped.includes(id));
                const rowId = `${section.id}:${hint.id}`;
                const editingThis = editing === rowId;
                return (
                  <li key={hint.id} className="type-body py-1.5 text-text-1">
                    <div className="flex items-center gap-3">
                      <span className="order-2 flex shrink-0 flex-wrap justify-end gap-1">
                        {chords.map((chord) => (
                          <KeyChip
                            key={chord}
                            className={cn(
                              "pointer-coarse:inline-flex",
                              !singleKeys && isCharacterKey(chord) && "line-through",
                            )}
                          >
                            {formatChord(chord)}
                          </KeyChip>
                        ))}
                      </span>
                      <span className="min-w-0 flex-1">
                        {hint.label}{" "}
                        {changed ? (
                          <span className="type-meta ml-1.5 text-text-2">changed by you</span>
                        ) : null}
                        {hint.note ? (
                          <span className="type-meta block text-text-2">{hint.note}</span>
                        ) : null}
                      </span>
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        className="order-3 text-text-2"
                        aria-label={`Change keys for ${hint.label}`}
                        title={`Change keys for ${hint.label}`}
                        aria-expanded={editingThis}
                        data-keys-editor={rowId}
                        onClick={() => setEditing(editingThis ? null : rowId)}
                      >
                        <Pencil />
                      </Button>
                    </div>
                    {editingThis ? (
                      <KeyEditor
                        label={hint.label}
                        actions={actions}
                        remapped={remapped}
                        onClose={() => closeEditor(rowId)}
                      />
                    ) : null}
                  </li>
                );
              })}
            </ul>
          </SettingGroup>
        ))}
      </div>
    </div>
  );
}

const sameKeys = (a: readonly string[], b: readonly string[]) => a.join("\n") === b.join("\n");

function several(changes: readonly KeysChange[]): [KeysChange, ...KeysChange[]] | null {
  const [first, ...others] = changes;
  return first ? [first, ...others] : null;
}

function KeyEditor({
  label,
  actions,
  remapped,
  onClose,
}: {
  label: string;
  actions: readonly Action[];
  remapped: readonly string[];
  onClose: () => void;
}) {
  const [texts, setTexts] = useState(() => actions.map((action) => chordsOf(action).join(", ")));
  const typed = useMemo(() => texts.map(parseKeyList), [texts]);
  const [checked, setChecked] = useState(typed);
  useEffect(() => {
    const timer = setTimeout(() => setChecked(typed), CHECK_DELAY_MS);
    return () => clearTimeout(timer);
  }, [typed]);
  const fields = actions.map((action, at) => {
    const keys = checked[at] ?? [];
    return {
      id: action.id,
      text: texts[at] ?? "",
      keys,
      settled: sameKeys(keys, typed[at] ?? []),
      changed: !sameKeys(keys, chordsOf(action)),
    };
  });
  const previews = useQueries({
    queries: fields.map(({ id, keys, changed }) => ({
      queryKey: ["keymap", "preview", id, keys],
      queryFn: () => updateKeys({ kind: "set_action", id, keys }, true),
      enabled: changed,
      retry: false,
      staleTime: 0,
    })),
  });
  const done = (what: string) => () => {
    toast.success(what, {
      description: "The terminal app uses this the next time it starts.",
    });
    onClose();
  };
  const save = useSaved(done(`${label} keys saved`));
  const reset = useSaved(done(`${label} has its default keys again`));
  const refused = save.data?.problems.length ? save.data.problems : (reset.data?.problems ?? []);
  const changes = fields.filter(({ changed }) => changed);
  const canSave =
    changes.length > 0 &&
    fields.every(({ settled }) => settled) &&
    fields.every(({ changed }, at) => {
      const preview = previews[at];
      return !changed || (preview?.isSuccess && preview.data.problems.length === 0);
    });
  const defaults = several(
    actions
      .filter(({ id }) => remapped.includes(id))
      .map(({ id }) => ({ kind: "reset_action", id })),
  );

  return (
    <form
      className="mt-2 space-y-2 rounded-md bg-subtle p-3"
      onKeyDown={(event) => {
        if (event.key !== "Escape" || isComposingKey(event.nativeEvent)) return;
        event.preventDefault();
        onClose();
      }}
      onSubmit={(event) => {
        event.preventDefault();
        const wanted = several(changes.map(({ id, keys }) => ({ kind: "set_action", id, keys })));
        if (!canSave || !wanted || refuseWhileDaemonDown("change keys")) return;
        save.mutate(wanted);
      }}
    >
      {fields.map(({ id, text, keys, settled, changed }, at) => {
        const preview = previews[at];
        const problems = changed ? (preview?.data?.problems ?? []) : [];
        const waiting = preview?.isFetching || !settled;
        return (
          <Fragment key={id}>
            <label className="type-body block font-medium" htmlFor={`keys-${id}`}>
              {at === 0 ? `Keys for ${label}, main one first` : `More keys for ${label}`}
            </label>
            <Input
              id={`keys-${id}`}
              value={text}
              onChange={({ target }) =>
                setTexts((all) => all.map((old, index) => (index === at ? target.value : old)))
              }
              placeholder="x, g x, Mod+Shift+k"
              className="h-8 text-sm"
              autoFocus={at === 0}
            />
            {changed || !settled ? (
              <p className="type-meta text-text-2" aria-live="polite">
                {waiting
                  ? "Checking…"
                  : problems.length > 0 || preview?.isError
                    ? null
                    : keys.length === 0
                      ? "No shortcut here. You can still find it with ⌘K."
                      : `Will be ${keys.map((key) => formatChord(key)).join(", ")} here and in the terminal app.`}
              </p>
            ) : null}
            <Problems problems={problems} own={[id]} />
            {preview?.isError ? (
              <p className="type-meta text-destructive">Couldn't check: {String(preview.error)}</p>
            ) : null}
          </Fragment>
        );
      })}
      <p className="type-meta text-text-2">
        Separate shortcuts with commas. Write Mod for ⌘ on a Mac and Ctrl elsewhere.
      </p>
      <Problems problems={refused} own={actions.map(({ id }) => id)} />
      <div className="flex flex-wrap gap-2">
        <Button type="submit" size="sm" disabled={!canSave || save.isPending}>
          Save
        </Button>
        {defaults ? (
          <Button
            type="button"
            size="sm"
            variant="outline"
            disabled={reset.isPending}
            onClick={() => {
              if (refuseWhileDaemonDown("change keys")) return;
              reset.mutate(defaults);
            }}
          >
            Use the default keys
          </Button>
        ) : null}
        <Button type="button" size="sm" variant="ghost" onClick={onClose}>
          Cancel
        </Button>
      </div>
    </form>
  );
}

function Problems({ problems, own }: { problems: readonly string[]; own: readonly string[] }) {
  return problems.length > 0 ? (
    <ul className="list-disc pl-4 type-meta text-destructive" aria-live="polite">
      {plainProblems(problems, own).map((problem) => (
        <li key={problem}>{problem}</li>
      ))}
    </ul>
  ) : null;
}
