import { Link } from "@tanstack/react-router";
import { Search } from "lucide-react";
import { useId, type ReactNode } from "react";

import type { SettingMatch } from "./settingsIndex";
import { KeyChip } from "@/components/KeyChip";
import { Input } from "@/components/ui/input";
import { shownShortcut } from "@/lib/actions/definition";
import { plural } from "@/lib/format";
import { useKeymapVersion } from "@/state/keymapStore";

export function SettingsSearch({
  query,
  matches,
  onQuery,
  onOpen,
}: {
  query: string;
  matches: readonly SettingMatch[];
  onQuery: (query: string) => void;
  onOpen: (match: SettingMatch) => void;
}) {
  useKeymapVersion();
  const id = useId();
  const key = shownShortcut("page.controls");
  const searching = query.trim().length > 0;
  return (
    <search className="block">
      <label htmlFor={id} className="sr-only">
        Find a setting
      </label>
      <form
        className="relative"
        onSubmit={(event) => {
          event.preventDefault();
          if (matches[0]) onOpen(matches[0]);
        }}
      >
        <Search
          aria-hidden
          className="pointer-events-none absolute left-2.5 top-1/2 size-4 -translate-y-1/2 text-text-3"
        />
        <Input
          id={id}
          type="search"
          name="setting"
          autoComplete="off"
          autoCorrect="off"
          spellCheck={false}
          enterKeyHint="go"
          placeholder="Find a setting"
          value={query}
          onChange={(event) => onQuery(event.target.value)}
          className="h-9 pl-8 pr-9 text-sm [&::-webkit-search-cancel-button]:hidden"
        />
        {key && !searching ? (
          <KeyChip className="pointer-events-none absolute right-2 top-1/2 -translate-y-1/2">
            {key}
          </KeyChip>
        ) : null}
      </form>
      <p role="status" className="sr-only">
        {searching ? `${plural(matches.length, "setting")} found` : ""}
      </p>
    </search>
  );
}

export function SettingsResults({
  query,
  matches,
  onPick,
}: {
  query: string;
  matches: readonly SettingMatch[];
  onPick: () => void;
}): ReactNode {
  if (matches.length === 0) {
    return (
      <p className="type-body px-2 text-text-2">
        No setting matches “{query.trim()}”. Try another word for it.
      </p>
    );
  }
  return (
    <ul aria-label="Matching settings">
      {matches.map((match) => (
        <li key={`${match.section}:${match.label}`}>
          <Link
            to="/settings/$section"
            params={{ section: match.section }}
            hash={match.anchor}
            onClick={onPick}
            className="flex min-h-10 flex-col justify-center rounded-md px-2 py-1.5 hover:bg-subtle/60 pointer-coarse:min-h-12"
          >
            <span className="type-body text-text-1">{match.label}</span>
            {match.label === match.sectionLabel ? null : (
              <span className="type-meta text-text-2">{match.sectionLabel}</span>
            )}
          </Link>
        </li>
      ))}
    </ul>
  );
}
