import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { definedShortcut } from "@/lib/actions/definition";
import { cn } from "@/lib/utils";

import { isFiltered, MESSAGES_VIEWS, NO_FILTER, type MessagesFilter } from "./filters";
import { useKeymapVersion } from "@/state/keymapStore";

const FILTER_BAR = '[data-testid="messages-filters"]';

export function focusFilterBar(): void {
  document.querySelector<HTMLElement>(`${FILTER_BAR} [role="combobox"]`)?.focus();
}

export function MessagesFilterBar({
  filter,
  counts,
  onChange,
}: {
  filter: MessagesFilter;
  counts: { matched: number; total: number } | null;
  onChange: (next: MessagesFilter) => void;
}) {
  useKeymapVersion();
  const filtered = isFiltered(filter);
  return (
    <div
      data-testid="messages-filters"
      data-choice-controls
      className="flex flex-wrap items-center gap-1.5 pb-2 pl-5 pr-3 pt-3"
    >
      <Select
        value={filter.turn ?? "attention"}
        onValueChange={(value) => {
          const choice = MESSAGES_VIEWS.find(([id]) => id === value);
          if (choice) onChange({ ...filter, turn: choice[2] });
        }}
      >
        <SelectTrigger
          aria-label="Show"
          aria-keyshortcuts={definedShortcut("messages.cycle-filter")}
          className="w-auto gap-1 rounded-none border-rule bg-transparent px-1.5 text-text-1"
        >
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {MESSAGES_VIEWS.map(([id, label]) => (
            <SelectItem key={id} value={id}>
              {label}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
      <Toggle
        label="Unread"
        on={filter.unread}
        onChange={(unread) => onChange({ ...filter, unread })}
      />
      <Toggle
        label="Past your pace"
        on={filter.pastPace}
        onChange={(pastPace) => onChange({ ...filter, pastPace })}
      />
      {filtered ? (
        <p className="type-body flex min-h-7 min-w-0 basis-full items-center justify-end gap-2 text-text-2">
          {counts ? (
            <>
              <span className="min-w-0 truncate">
                {counts.matched} shown · {counts.total} need attention
              </span>
              <span aria-hidden="true" className="shrink-0">
                ·
              </span>
            </>
          ) : null}
          <button
            type="button"
            onClick={() => onChange(NO_FILTER)}
            className="shrink-0 text-text-1 underline underline-offset-2 outline-none focus-visible:ring-2 focus-visible:ring-signal"
          >
            Clear filters
          </button>
        </p>
      ) : null}
    </div>
  );
}

function Toggle({
  label,
  on,
  onChange,
}: {
  label: string;
  on: boolean;
  onChange: (on: boolean) => void;
}) {
  return (
    <button
      type="button"
      aria-pressed={on}
      onClick={() => onChange(!on)}
      className={cn(
        "h-7 whitespace-nowrap border px-1.5 text-xs outline-none focus-visible:ring-2 focus-visible:ring-signal",
        on
          ? "border-transparent bg-signal-soft text-text-1"
          : "border-rule text-text-2 hover:text-text-1",
      )}
    >
      {label}
    </button>
  );
}
