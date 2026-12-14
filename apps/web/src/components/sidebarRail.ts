import { Inbox, type LucideIcon } from "lucide-react";

import { MODE_GLYPHS, type ModeGlyphId } from "@/components/ModeMark";
import { RAIL_PATHS, railCount, type Rail, type RailEntry } from "@/features/modes/rail";
import { shownShortcut } from "@/lib/actions/definition";

export interface RailNavEntry {
  key: string;
  to: string;
  label: string;
  Icon: LucideIcon;
  shortcut?: string;
  group: string;
  count?: number;
  badge: boolean;
  early?: string;
  header?: string;
}

const NAV_ACTIONS: Readonly<Record<string, string>> = {
  now: "nav.now",
  messages: "nav.messages",
  todo: "nav.todo",
  updates: "nav.updates",
  reading: "nav.reading",
  archive: "nav.archive-mode",
  inbox: "nav.inbox",
};

const FALLBACK: Pick<RailEntry, "id" | "name" | "key" | "group">[] = [
  { id: "now", name: "Now", key: "", group: "home" },
  { id: "messages", name: "Messages", key: "", group: "modes" },
  { id: "todo", name: "Todos", key: "", group: "modes" },
  { id: "updates", name: "Notices", key: "", group: "modes" },
  { id: "reading", name: "Newsletters", key: "", group: "modes" },
  { id: "archive", name: "Records", key: "", group: "modes" },
  { id: "inbox", name: "Inbox", key: "", group: "lens" },
];

export function railNavEntries(rail: Rail | undefined): RailNavEntry[] {
  const entries: Pick<RailEntry, "id" | "name" | "key" | "group">[] = rail?.entries ?? FALLBACK;
  return entries.map((entry) => {
    const full = entry as Partial<RailEntry>;
    const count = full.status ? railCount(full as RailEntry) : null;
    return {
      key: entry.id,
      to: RAIL_PATHS[entry.id] ?? "/now",
      label: entry.name,
      Icon: MODE_GLYPHS[entry.id as ModeGlyphId] ?? Inbox,
      shortcut: Object.hasOwn(NAV_ACTIONS, entry.id)
        ? shownShortcut(NAV_ACTIONS[entry.id]!)
        : entry.key || undefined,
      group: entry.group,
      count: count?.value,
      badge: count?.badge ?? false,
      early: full.status === "early" ? (full.early_note ?? "Early version") : undefined,
      header: full.header ?? undefined,
    };
  });
}
