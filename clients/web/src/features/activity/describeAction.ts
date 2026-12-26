const WORDS: Record<string, string> = {
  "mail.archive": "Archived",
  "mail.trash": "Moved to Trash",
  "mail.star": "Starred",
  "mail.unstar": "Unstarred",
  "mail.read": "Marked read",
  "mail.unread": "Marked unread",
  "mail.snooze": "Snoozed",
  "mail.unsnooze": "Woke a snoozed conversation",
  "mail.label": "Added a label",
  "mail.unlabel": "Removed a label",
  "mail.move": "Moved",
  "mail.mark_spam": "Marked as spam",
  "mail.send": "Sent",
  "mail.reply": "Replied",
  "mail.forward": "Forwarded",
  "mail.route": "Chose where a sender goes",
  "mail.unsubscribe": "Unsubscribed",
  "mail.unsubscribe_purge": "Unsubscribed and cleared old mail",
  "mail.unsubscribe_page": "Opened an unsubscribe page",
  "mail.unsubscribe_preview.commit": "Asked to unsubscribe",
  "mail.calendar_rsvp": "Answered an invite",
  "draft.create": "Started a draft",
  "draft.ensure_reply": "Opened a reply",
  "draft.save": "Saved a draft",
  "draft.update": "Edited a draft",
  "draft.discard": "Discarded a draft",
  "account.add": "Added an account",
  "account.remove": "Removed an account",
  "account.rename": "Renamed an account",
  "account.signin": "Signed in to an account",
  "account.sync": "Synced an account",
  "app.start": "mxr started",
  "app.stop": "mxr stopped",
  "activity.paused": "Paused recording",
  "activity.resumed": "Resumed recording",
  "activity.exported": "Exported activity",
  "activity.pruned": "Cleared old activity",
  "activity.redacted": "Erased details",
  "desk.done": "Finished here",
  "desk.later": "Put off until later",
  "message.pin": "Pinned a message",
  "message.unpin": "Unpinned a message",
  "messages.got_it": "Marked a conversation as handled",
  "mail.undo": "Undid a change",
  "thread.open": "Opened a conversation",
  "thread.close": "Closed a conversation",
  "thread.summarize": "Summarised a conversation",
  "thread.flag_reply_later": "Saved a reply for later",
  "thread.unflag_reply_later": "Cleared a reply for later",
  "search.run": "Searched",
  "search.save": "Saved a search",
  "search.rename": "Renamed a saved search",
  "search.delete": "Deleted a saved search",
  "rule.create": "Created a rule",
  "rule.update": "Changed a rule",
  "rule.delete": "Deleted a rule",
  "rule.test": "Tested a rule",
  "screener.allow": "Let a sender in",
  "screener.block": "Blocked a sender",
  "screener.snooze": "Put off a sender",
  "snippet.create": "Created a snippet",
  "snippet.delete": "Deleted a snippet",
  "reminder.set": "Set a reminder",
  "reminder.clear": "Cleared a reminder",
  "todo.done": "Finished a todo",
  "todo.edit": "Edited a todo",
  "todo.dismiss": "Dismissed a todo",
  "todo.schedule": "Scheduled a todo",
  "reading.open": "Opened an article",
  "reading.read": "Read an article",
  "reading.later": "Saved an article for later",
};

export const SOURCE_NAMES = {
  web: "This app",
  tui: "Terminal app",
  cli: "Command line",
  assistant: "Assistant",
  agent: "An outside assistant",
  mcp: "A connected tool",
  script: "A script",
  human: "You",
  daemon: "mxr itself",
} as const;

export function describeSource(source: string): string {
  return (SOURCE_NAMES as Record<string, string>)[source] ?? source;
}

export function describeContext(context: unknown): string {
  if (typeof context !== "object" || context === null) return "";
  const { query, subject, name } = context as Record<string, unknown>;
  if (typeof query === "string" && query) return `"${query}"`;
  if (typeof subject === "string") return subject;
  return typeof name === "string" ? name : "";
}

function wasOnlyAPreview(context: unknown): boolean {
  return (
    typeof context === "object" &&
    context !== null &&
    "dry_run" in context &&
    context.dry_run === true
  );
}

export function describeAction(action: string, context?: unknown): string {
  if (action === "mail.unsubscribe_purge" && wasOnlyAPreview(context))
    return "Looked at unsubscribing";
  const known = WORDS[action];
  if (known) return known;
  const plain = action.replace(/[._]+/g, " ").trim();
  return plain ? plain.charAt(0).toUpperCase() + plain.slice(1) : action;
}

export function isRecordingPaused(
  marker: { action: string; context?: unknown } | undefined,
  now: number,
): boolean {
  if (marker?.action !== "activity.paused") return false;
  const { context } = marker;
  if (typeof context !== "object" || context === null || !("until" in context)) return true;
  return typeof context.until === "number" ? context.until > now : true;
}
