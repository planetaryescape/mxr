import { useMutation, useQuery } from "@tanstack/react-query";
import { Pencil } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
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
import { applyServedKeymap } from "@/lib/actions/servedKeymap";
import { refuseWhileDaemonDown } from "@/lib/daemonAvailability";
import { isComposingKey } from "@/lib/keys/composition";
import { cn } from "@/lib/utils";
import { isCharacterKey, useKeymapStore } from "@/state/keymapStore";

import { updateKeys, type KeysChange, type KeysUpdate } from "./keysApi";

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
    mutationFn: (change: KeysChange) => updateKeys(change, false),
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
  const [editing, setEditing] = useState<{ row: string; closed: readonly string[] } | null>(null);
  const closeEditor = (row: string, id: string, actionIds: readonly string[]) => {
    const closed = [...(editing?.row === row ? editing.closed : []), id];
    const left = actionIds.find((other) => !closed.includes(other));
    setEditing(left ? { row, closed } : null);
    const next = left
      ? `#${CSS.escape(`keys-${left}`)}`
      : `[data-keys-editor="${CSS.escape(row)}"]`;
    requestAnimationFrame(() => document.querySelector<HTMLElement>(next)?.focus());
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
            {problems.map((problem) => (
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
                const editingThis = editing?.row === rowId;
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
                        onClick={() => setEditing(editingThis ? null : { row: rowId, closed: [] })}
                      >
                        <Pencil />
                      </Button>
                    </div>
                    {(editingThis ? actions : []).map((action, at) =>
                      editing?.closed.includes(action.id) ? null : (
                        <KeyEditor
                          key={action.id}
                          id={action.id}
                          label={at === 0 ? action.label : `${action.label} (second shortcut)`}
                          keys={chordsOf(action)}
                          first={at === 0}
                          remapped={remapped.includes(action.id)}
                          onClose={() =>
                            closeEditor(
                              rowId,
                              action.id,
                              actions.map(({ id }) => id),
                            )
                          }
                        />
                      ),
                    )}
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

function KeyEditor({
  id,
  label,
  keys,
  first,
  remapped,
  onClose,
}: {
  id: string;
  label: string;
  keys: string[];
  first: boolean;
  remapped: boolean;
  onClose: () => void;
}) {
  const [text, setText] = useState(keys.join(", "));
  const typed = useMemo(() => parseKeyList(text), [text]);
  const [checked, setChecked] = useState(typed);
  useEffect(() => {
    const timer = setTimeout(() => setChecked(typed), CHECK_DELAY_MS);
    return () => clearTimeout(timer);
  }, [typed]);
  const unchanged = checked.join("\n") === keys.join("\n");
  const preview = useQuery({
    queryKey: ["keymap", "preview", id, checked],
    queryFn: () => updateKeys({ kind: "set_action", id, keys: checked }, true),
    enabled: !unchanged,
    retry: false,
    staleTime: 0,
  });
  const done = (what: string) => () => {
    toast.success(what, {
      description: "The terminal app uses this the next time it starts.",
    });
    onClose();
  };
  const save = useSaved(done(`${label} keys saved`));
  const reset = useSaved(done(`${label} has its default keys again`));
  const settled = checked.join("\n") === typed.join("\n");
  const problems = save.data?.problems.length
    ? save.data.problems
    : reset.data?.problems.length
      ? reset.data.problems
      : (preview.data?.problems ?? []);
  const canSave = settled && !unchanged && preview.isSuccess && preview.data.problems.length === 0;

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
        save.mutate({ kind: "set_action", id, keys: checked });
      }}
    >
      <label className="type-body block font-medium" htmlFor={`keys-${id}`}>
        Keys for {label}, main one first
      </label>
      <Input
        id={`keys-${id}`}
        value={text}
        onChange={(event) => setText(event.target.value)}
        placeholder="x, g x, Mod+Shift+k"
        className="h-8 text-sm"
        autoFocus={first}
      />
      <p className="type-meta text-text-2" aria-live="polite">
        {unchanged
          ? "Separate shortcuts with commas. Write Mod for ⌘ on a Mac and Ctrl elsewhere."
          : preview.isFetching || !settled
            ? "Checking…"
            : problems.length > 0
              ? null
              : checked.length === 0
                ? `${label} will have no shortcut. You can still find it with ⌘K.`
                : `${label} will be ${checked.map((key) => formatChord(key)).join(", ")} here and in the terminal app.`}
      </p>
      {problems.length > 0 ? (
        <ul className="list-disc pl-4 type-meta text-destructive" aria-live="polite">
          {problems.map((problem) => (
            <li key={problem}>{problem}</li>
          ))}
        </ul>
      ) : null}
      {preview.isError ? (
        <p className="type-meta text-destructive">Couldn't check: {String(preview.error)}</p>
      ) : null}
      <div className="flex flex-wrap gap-2">
        <Button type="submit" size="sm" disabled={!canSave || save.isPending}>
          Save
        </Button>
        {remapped ? (
          <Button
            type="button"
            size="sm"
            variant="outline"
            disabled={reset.isPending}
            onClick={() => {
              if (refuseWhileDaemonDown("change keys")) return;
              reset.mutate({ kind: "reset_action", id });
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
