const ROUTE_TITLES: Record<string, string> = {
  accounts: "Accounts",
  analytics: "Analytics",
  arrivals: "Arrivals",
  records: "Records",
  deliveries: "Deliveries",
  desk: "Desk",
  focus: "Focus",
  compose: "Compose",
  diagnostics: "Diagnostics",
  dev: "Development tools",
  drafts: "Drafts",
  invites: "Calendar invites",
  messages: "Messages",
  owed: "Owed replies",
  m: "Mail",
  now: "Now",
  onboarding: "Welcome",
  newsletters: "Newsletters",
  rules: "Rules",
  reply: "Reply",
  "reply-queue": "Reply later",
  screener: "Screener",
  search: "Search",
  settings: "Settings",
  snoozed: "Snoozed",
  notices: "Notices",
  todos: "Todos",
  sender: "Sender",
  subscriptions: "Subscriptions",
  activity: "Activity",
  jobs: "Jobs",
};

const SETTINGS_TITLES: Record<string, string> = {
  about: "About",
  accounts: "Accounts",
  compose: "Compose settings",
  keybindings: "Keyboard settings",
  llm: "Assistant settings",
  notifications: "Notifications settings",
  reader: "Reading settings",
  snippets: "Snippets settings",
  sound: "Sound settings",
  theme: "Appearance settings",
  token: "Connection settings",
  voice: "Writing style settings",
};

export function routeTitleForPath(pathname: string): string {
  const [section, subsection] = pathname.split("/").filter(Boolean);
  if (!section) return "Now";
  if (section === "settings") {
    const title = SETTINGS_TITLES[subsection ?? ""];
    return Object.hasOwn(SETTINGS_TITLES, subsection ?? "") && typeof title === "string"
      ? title
      : "Settings";
  }
  const title = ROUTE_TITLES[section];
  return Object.hasOwn(ROUTE_TITLES, section) && typeof title === "string" ? title : "mxr";
}
