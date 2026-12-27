import {
  Bell,
  BookOpen,
  BookOpenText,
  Info,
  KeyRound,
  Keyboard,
  LayoutGrid,
  MessageSquareText,
  PenLine,
  Palette,
  Pencil,
  ShieldCheck,
  TextQuote,
  Volume2,
  Users,
  type LucideIcon,
} from "lucide-react";
import type { ReactNode } from "react";

import { AboutSection } from "./AboutSection";
import { AppearanceSection } from "./AppearanceSection";
import { ComposeSettingsSection } from "./ComposeSettingsSection";
import { KeybindingsSection } from "./KeybindingsSection";
import { LlmSettingsSection } from "./LlmSettingsSection";
import { MarginaliaSection } from "./MarginaliaSection";
import { NotificationsSection } from "./NotificationsSection";
import { ReaderSection } from "./ReaderSection";
import { RemoteAccessSection } from "./RemoteAccessSection";
import type { SearchableSection } from "./settingsIndex";
import { SettingGroup } from "./settingsParts";
import { SnippetsSection } from "./SnippetsSection";
import { SoundSection } from "./SoundSection";
import { TokenSection } from "./TokenSection";
import { VoiceSection } from "./VoiceSection";
import { AccountsList, AddAccountButton } from "@/features/accounts/AccountsList";
import { SettingsApps } from "@/features/apps/AppList";

export interface SettingsSection extends SearchableSection {
  icon: LucideIcon;
  render: () => ReactNode;
}

export const SECTION_GROUPS: readonly (readonly SettingsSection[])[] = [
  [
    {
      id: "theme",
      label: "Appearance",
      description: "Where mxr opens and how it looks.",
      icon: Palette,
      render: () => <AppearanceSection />,
      aliases: ["density", "appearance", "display"],
    },
    {
      id: "reader",
      label: "Reading",
      description: "How your lists and conversations open.",
      icon: BookOpen,
      render: () => <ReaderSection />,
      aliases: ["reading"],
    },
    {
      id: "keybindings",
      label: "Keyboard",
      description: "Every shortcut, and how to change one.",
      icon: Keyboard,
      render: () => <KeybindingsSection />,
      aliases: ["keyboard", "shortcuts", "keys"],
    },
    {
      id: "notifications",
      label: "Notifications",
      description: "Who may interrupt you.",
      icon: Bell,
      render: () => <NotificationsSection />,
    },
    {
      id: "sound",
      label: "Sound",
      description: "Short, soft tones. Off until you turn them on.",
      icon: Volume2,
      render: () => <SoundSection />,
      aliases: ["sounds"],
    },
  ],
  [
    {
      id: "compose",
      label: "Compose",
      description: "Editor, undo and signatures.",
      icon: Pencil,
      render: () => <ComposeSettingsSection />,
      aliases: ["signatures"],
    },
    {
      id: "snippets",
      label: "Snippets",
      description: "Text you insert by typing ;name.",
      icon: TextQuote,
      render: () => <SnippetsSection />,
    },
    {
      id: "voice",
      label: "Writing style",
      description: "So that drafts sound like you.",
      icon: PenLine,
      render: () => <VoiceSection />,
      aliases: ["writing-style"],
    },
    {
      id: "llm",
      label: "Assistant and summaries",
      description: "What writes summaries and drafts.",
      icon: MessageSquareText,
      render: () => <LlmSettingsSection />,
      aliases: ["assistant", "summaries"],
    },
  ],
  [
    {
      id: "accounts",
      label: "Accounts",
      description: "The mailboxes mxr looks after.",
      icon: Users,
      render: () => (
        <SettingGroup label="Your accounts" actions={<AddAccountButton variant="outline" />}>
          <AccountsList />
        </SettingGroup>
      ),
    },
    {
      id: "marginalia",
      label: "Marginalia",
      description: "Send newsletters to Marginalia, a separate reading app.",
      icon: BookOpenText,
      render: () => <MarginaliaSection />,
    },
    {
      id: "apps",
      label: "Apps",
      description: "Other mxr apps you can add.",
      icon: LayoutGrid,
      render: () => <SettingsApps />,
    },
    {
      id: "devices",
      label: "Devices & passkeys",
      description: "Who can sign in, and from where.",
      icon: ShieldCheck,
      render: () => <RemoteAccessSection />,
      aliases: ["passkeys", "remote", "devices-and-passkeys"],
    },
    {
      id: "token",
      label: "Connection",
      description: "How this browser connects to mxr.",
      icon: KeyRound,
      render: () => <TokenSection />,
      aliases: ["connection"],
    },
    {
      id: "about",
      label: "About",
      description: "Your version and where mail is kept.",
      icon: Info,
      render: () => <AboutSection />,
    },
  ],
];

export const SECTIONS: readonly SettingsSection[] = SECTION_GROUPS.flat();

export function findSection(id: string): SettingsSection | undefined {
  return SECTIONS.find((section) => section.id === id || section.aliases?.includes(id));
}
