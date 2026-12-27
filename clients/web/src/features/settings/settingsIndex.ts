import { getToken } from "@/lib/tokenStorage";
import { desktopApp } from "@/features/desktop/desktopApp";

export interface SettingEntry {
  section: string;
  label: string;
  words?: string;
  only?: "desktop" | "web address";
}

export const SETTINGS: readonly SettingEntry[] = [
  { section: "theme", label: "Home", words: "start page first screen open inbox now landing" },
  {
    section: "theme",
    label: "Theme",
    words: "dark mode light mode night colour color paper warm soft",
  },
  {
    section: "theme",
    label: "Row height",
    words: "density compact comfortable spacing taller shorter rows",
  },
  {
    section: "theme",
    label: "Text size",
    words: "font size bigger larger smaller letters zoom scale magnify",
  },
  { section: "theme", label: "Motion", words: "animation reduce transitions movement" },
  { section: "theme", label: "Contrast", words: "accessibility stronger text legibility" },
  { section: "reader", label: "Layout", words: "split full page pane preview" },
  { section: "reader", label: "Open messages as", words: "html plain text formatted clean view" },
  {
    section: "reader",
    label: "List shows",
    words: "conversations threads messages group threading",
  },
  {
    section: "reader",
    label: "Designed mail in dark themes",
    words: "html canvas background white original dark mode",
  },
  {
    section: "reader",
    label: "Always load images from",
    words: "remote images pictures tracking pixels block senders",
  },
  {
    section: "keybindings",
    label: "Single-key shortcuts",
    words: "keyboard hotkeys turn off speech input accidental",
  },
  {
    section: "keybindings",
    label: "New message from any app",
    words: "global hotkey system wide shortcut compose write mac",
    only: "desktop",
  },
  {
    section: "keybindings",
    label: "Change a shortcut",
    words: "remap rebind keys hotkeys keybindings customise customize",
  },
  {
    section: "notifications",
    label: "Notify me about new mail",
    words: "alerts browser push desktop banner",
  },
  {
    section: "notifications",
    label: "Notify me about",
    words: "everyone every message all new mail people to-dos vip only quiet interrupt",
  },
  { section: "notifications", label: "VIPs", words: "important people senders priority" },
  {
    section: "sound",
    label: "Play a soft sound when I finish something",
    words: "completion chime tone noise mute silent audio done",
  },
  { section: "sound", label: "Volume", words: "loud quiet audio" },
  { section: "sound", label: "After sending", words: "send chime tone" },
  {
    section: "sound",
    label: "After finishing or archiving",
    words: "archive done to-do tick chime tone",
  },
  { section: "sound", label: "After snoozing", words: "snooze later chime tone" },
  { section: "sound", label: "When nothing is left", words: "all done zero inbox finished" },
  { section: "compose", label: "Draft with", words: "model ai write reply generate" },
  { section: "compose", label: "Editor", words: "rich text plain vim markdown formatting" },
  { section: "compose", label: "Time to undo a send", words: "undo send delay cancel recall" },
  { section: "compose", label: "Default account", words: "from address send as sender" },
  { section: "compose", label: "Signatures", words: "sign off footer name" },
  { section: "snippets", label: "Add a snippet", words: "template canned reply saved text" },
  { section: "snippets", label: "Your snippets", words: "templates canned replies saved text" },
  { section: "voice", label: "Learned from", words: "voice tone profile sent mail rebuild" },
  {
    section: "llm",
    label: "Summaries and writing help",
    words: "ai language model llm enable turn off assistant",
  },
  {
    section: "llm",
    label: "Use details about people",
    words: "privacy cloud relationship data share",
  },
  {
    section: "llm",
    label: "Model",
    words: "ai llm ollama openai claude gpt provider address url",
  },
  { section: "llm", label: "What each feature uses", words: "routes models status fallback keys" },
  {
    section: "marginalia",
    label: "Marginalia address",
    words: "reading app newsletters highlights connect",
  },
  {
    section: "apps",
    label: "More mxr apps",
    words: "install download email to-dos todos raycast extension companion",
  },
  {
    section: "devices",
    only: "web address",
    label: "Passkeys",
    words: "sign in touch id face id security key",
  },
  {
    section: "devices",
    only: "web address",
    label: "Sign in another browser or phone",
    words: "qr code scan mobile",
  },
  {
    section: "devices",
    only: "web address",
    label: "Waiting for approval",
    words: "approve requests pending",
  },
  {
    section: "devices",
    only: "web address",
    label: "Paired computers",
    words: "revoke cli terminal extension",
  },
  {
    section: "devices",
    only: "web address",
    label: "This browser",
    words: "sign out log out session",
  },
  { section: "token", label: "Access key", words: "token bridge connect reconnect password auth" },
  { section: "accounts", label: "Your accounts", words: "mailbox gmail outlook imap add remove" },
  { section: "about", label: "Version", words: "release update number build" },
];

export function settingAnchor(label: string): string {
  return `setting-${label
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "")}`;
}

function isHere(place: NonNullable<SettingEntry["only"]>): boolean {
  return place === "desktop" ? Boolean(desktopApp()) : getToken() === "browser-session";
}

export function listedSettings(): readonly SettingEntry[] {
  return SETTINGS.filter((entry) => !entry.only || isHere(entry.only));
}

export interface SearchableSection {
  id: string;
  label: string;
  description: string;
  aliases?: readonly string[];
}

export interface SettingMatch {
  section: string;
  sectionLabel: string;
  label: string;
  anchor?: string;
}

function wordsOf(text: string): string[] {
  return text
    .toLowerCase()
    .split(/[^a-z0-9]+/)
    .filter(Boolean);
}

function rank(terms: readonly string[], label: string, rest: string): number | null {
  const name = wordsOf(label);
  const all = [...name, ...wordsOf(rest)];
  const within = (words: readonly string[]) =>
    terms.every((term) => words.some((word) => word.startsWith(term)));
  if (!within(all)) return null;
  if (name[0]?.startsWith(terms[0]!) && within(name)) return 0;
  return within(name) ? 1 : 2;
}

export function findSettings(
  query: string,
  sections: readonly SearchableSection[],
): SettingMatch[] {
  const terms = wordsOf(query);
  if (terms.length === 0) return [];
  const found: { match: SettingMatch; rank: number }[] = [];
  for (const section of sections) {
    const own = rank(
      terms,
      section.label,
      `${section.description} ${(section.aliases ?? []).join(" ")}`,
    );
    if (own !== null) {
      found.push({
        rank: own,
        match: { section: section.id, sectionLabel: section.label, label: section.label },
      });
    }
    for (const entry of listedSettings()) {
      if (entry.section !== section.id) continue;
      const score = rank(terms, entry.label, `${section.label} ${entry.words ?? ""}`);
      if (score === null) continue;
      found.push({
        rank: score,
        match: {
          section: section.id,
          sectionLabel: section.label,
          label: entry.label,
          anchor: settingAnchor(entry.label),
        },
      });
    }
  }
  return found.toSorted((a, b) => a.rank - b.rank).map((item) => item.match);
}
