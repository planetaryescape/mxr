import { Building2, Cloud, Mail, Server } from "lucide-react";

import type { AccountDiscovery, ImapAccountInput } from "@/features/accounts/api";

export type Provider =
  | "gmail"
  | "outlook_work"
  | "outlook_personal"
  | "icloud"
  | "fastmail"
  | "imap";

export const PROVIDER_TILES = [
  { id: "gmail" as const, label: "Gmail", description: "Google personal or Workspace", Icon: Mail },
  {
    id: "outlook_work" as const,
    label: "Microsoft 365",
    description: "Work or school email",
    Icon: Building2,
  },
  {
    id: "outlook_personal" as const,
    label: "Outlook.com",
    description: "Outlook, Hotmail, or Live",
    Icon: Mail,
  },
  {
    id: "icloud" as const,
    label: "iCloud Mail",
    description: "Apple iCloud email",
    Icon: Cloud,
  },
  {
    id: "fastmail" as const,
    label: "Fastmail",
    description: "Fastmail account",
    Icon: Mail,
  },
  {
    id: "imap" as const,
    label: "Other email",
    description: "Custom IMAP and SMTP",
    Icon: Server,
  },
];

interface ImapPreset {
  imapHost: string;
  smtpHost: string;
  helpUrl: string;
  helpLinkText: string;
  instructions: string[];
}

export const IMAP_PRESETS: Partial<Record<Provider, ImapPreset>> = {
  icloud: {
    imapHost: "imap.mail.me.com",
    smtpHost: "smtp.mail.me.com",
    helpUrl: "https://account.apple.com",
    helpLinkText: "Open account.apple.com",
    instructions: [
      "Sign in at account.apple.com with your Apple Account.",
      "Open Sign-In and Security, select App-Specific Passwords, and create a password named mxr.",
      "Paste that 16-character password below instead of your regular Apple password.",
    ],
  },
  fastmail: {
    imapHost: "imap.fastmail.com",
    smtpHost: "smtp.fastmail.com",
    helpUrl: "https://www.fastmail.help/hc/en-us/articles/360058752854-App-passwords",
    helpLinkText: "Open Fastmail app-password guide",
    instructions: [
      "Open Fastmail Settings, then Privacy & Security, then Connected apps & API tokens.",
      "Select Manage app passwords and access, then create an app password with IMAP and SMTP access.",
      "Paste that app password below instead of your regular Fastmail password.",
    ],
  },
};

export type OauthProvider = "gmail" | "outlook_work" | "outlook_personal";

export function isOauthProvider(provider: Provider): provider is OauthProvider {
  return provider === "gmail" || provider === "outlook_work" || provider === "outlook_personal";
}

export function providerLabel(provider: Provider): string {
  return PROVIDER_TILES.find((tile) => tile.id === provider)?.label ?? provider;
}

function defaultImapUsername(provider: Provider, address: string): string {
  return provider === "icloud" ? address.replace(/@(icloud|me|mac)\.com$/i, "") : address;
}

export function imapDraft(
  provider: Provider,
  email: string,
  found?: AccountDiscovery,
): ImapAccountInput {
  const preset = IMAP_PRESETS[provider];
  return {
    name: email,
    email,
    imapHost: found?.imap?.host ?? preset?.imapHost ?? "",
    imapPort: found?.imap?.port ?? 993,
    imapTlsMode: found?.imap?.tls_mode,
    imapMaxConnections: 4,
    smtpHost: found?.smtp?.host ?? preset?.smtpHost ?? "",
    smtpPort: found?.smtp?.port ?? 587,
    smtpTlsMode: found?.smtp?.tls_mode,
    username: email,
    imapUsername: found?.imap?.username ?? defaultImapUsername(provider, email),
    smtpUsername: found?.smtp?.username ?? email,
    password: "",
    smtpPassword: "",
  };
}
