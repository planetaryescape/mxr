import { useMutation, useQuery } from "@tanstack/react-query";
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

const reasonOf = (error: unknown) => (error instanceof Error ? error.message : String(error));

const NEXT_START = "The terminal app uses this the next time it starts.";

function useSaved(onSaved: (update: KeysUpdate) => void) {
  return useMutation({
    mutationFn: (change: KeysChange) => updateKeys(change, false),
    onSuccess: (update) => {
      if (!update.saved) return;
      applyServedKeymap(update.keymap);
      onSaved(update);
    },
    onError: (error) =>
      toast.error("Couldn't save your shortcuts", { description: reasonOf(error) }),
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
      { description: NEXT_START },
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
          toggle.mutate({ kind: "single_keys", on });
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

type NewKeys = readonly (readonly [id: string, keys: string[] | null])[];

function changeOf(all: NewKeys): KeysChange {
  const [first, ...others] = all;
  if (!first || others.length > 0) return { kind: "actions", keys: Object.fromEntries(all) };
  const [id, keys] = first;
  return keys ? { kind: "set_action", id, keys } : { kind: "reset_action", id };
}

const inTerminal = (update: KeysUpdate | undefined, id: string) =>
  update?.keymap.actions.find((action) => action.id === id)?.clients.includes("tui") ?? false;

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
  const ids = actions.map(({ id }) => id);
  const changes = fields.filter(({ changed }) => changed);
  const change = changeOf(changes.map(({ id, keys }) => [id, keys]));
  const settled = fields.every((field) => field.settled);
  const inBoth = fields.flatMap(({ keys }, at) =>
    keys.filter((key) => fields.slice(0, at).some((earlier) => earlier.keys.includes(key))),
  );
  const preview = useQuery({
    queryKey: ["keymap", "preview", change],
    queryFn: () => updateKeys(change, true),
    enabled: changes.length > 0 && inBoth.length === 0,
    retry: false,
    staleTime: 0,
  });
  const done = (what: string) => (update: KeysUpdate) => {
    toast.success(
      what,
      ids.some((id) => inTerminal(update, id)) ? { description: NEXT_START } : undefined,
    );
    onClose();
  };
  const save = useSaved(done(`${label} keys saved`));
  const reset = useSaved(done(`${label} has its default keys again`));
  const checking = !settled || preview.isFetching;
  const problems =
    inBoth.length > 0
      ? inBoth.map((key) => `${formatChord(key)} is in both fields. Keep it in one of them.`)
      : plainProblems(
          (changes.length > 0 ? preview.data?.problems : undefined) ??
            save.data?.problems ??
            reset.data?.problems ??
            [],
          ids,
        );
  const allowed =
    changes.length > 0 &&
    inBoth.length === 0 &&
    preview.isSuccess &&
    preview.data.problems.length === 0;
  const canSave = allowed && !checking;
  const mine = ids.filter((id) => remapped.includes(id));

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
        if (!canSave || refuseWhileDaemonDown("change keys")) return;
        save.mutate(change);
      }}
    >
      {fields.map(({ id, text, keys, changed }, at) => (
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
          {canSave && changed ? (
            <p className="type-meta text-text-2" aria-live="polite">
              {keys.length === 0
                ? "No shortcut here. You can still find it with ⌘K."
                : `Will be ${keys.map((key) => formatChord(key)).join(", ")} here${
                    inTerminal(preview.data, id) ? " and in the terminal app" : ""
                  }.`}
            </p>
          ) : null}
        </Fragment>
      ))}
      <div aria-live="polite" className="type-meta">
        {checking ? (
          <p className="text-text-2">Checking…</p>
        ) : problems.length > 0 ? (
          <ul className="list-disc pl-4 text-destructive">
            {problems.map((problem) => (
              <li key={problem}>{problem}</li>
            ))}
          </ul>
        ) : preview.isError ? (
          <p className="text-destructive">Couldn't check these keys: {reasonOf(preview.error)}</p>
        ) : null}
      </div>
      <p className="type-meta text-text-2">
        Separate shortcuts with commas. Write Mod for ⌘ on a Mac and Ctrl elsewhere.
      </p>
      <div className="flex flex-wrap gap-2">
        <Button type="submit" size="sm" disabled={!canSave || save.isPending}>
          Save
        </Button>
        {mine.length > 0 ? (
          <Button
            type="button"
            size="sm"
            variant="outline"
            disabled={reset.isPending}
            onClick={() => {
              if (refuseWhileDaemonDown("change keys")) return;
              reset.mutate(changeOf(mine.map((id) => [id, null])));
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
