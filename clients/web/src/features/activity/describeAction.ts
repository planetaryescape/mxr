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
  "mail.route": "Routed a sender",
  "mail.unsubscribe": "Unsubscribed",
  "mail.unsubscribe_purge": "Unsubscribed and cleared old mail",
  "mail.calendar_rsvp": "Answered an invite",
  "draft.create": "Started a draft",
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
  "activity.pruned": "Pruned old activity",
  "activity.redacted": "Redacted entries",
  "desk.done": "Finished here",
  "desk.later": "Put off until later",
  "message.pin": "Pinned a message",
  "message.unpin": "Unpinned a message",
  "messages.got_it": "Marked a conversation as handled",
};

export function describeAction(action: string): string {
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
