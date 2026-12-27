import type { DaemonEvent } from "@/api/events";
import type { NotifyAbout } from "@/state/uiPrefsStore";

export interface MailAlert {
  title: string;
  body: string;
  tag: string;
  threadId: string | null;
}

export interface AlertChoice {
  about: NotifyAbout;
  vips: readonly string[];
}

interface Arrival {
  messageId: string;
  threadId: string;
  email: string;
  name: string;
  subject: string;
}

export function mailAlert(event: DaemonEvent, { about, vips }: AlertChoice): MailAlert | null {
  if (event.type === "PeopleAndTodosArrived") {
    if (about !== "people-and-todos") return null;
    return alertFor(
      event.items
        .map((item) => ({
          messageId: item.message_id,
          threadId: item.thread_id,
          email: item.sender_email,
          name: item.sender_name || item.sender_email,
          subject: item.subject,
        }))
        .filter((arrival) => !isVip(arrival.email, vips)),
    );
  }
  if (event.type !== "NewMessages") return null;
  const arrivals = event.envelopes.map((envelope) => ({
    messageId: envelope.id,
    threadId: envelope.thread_id,
    email: envelope.from.email,
    name: envelope.from.name || envelope.from.email,
    subject: envelope.subject,
  }));
  return about === "everything"
    ? alertFor(arrivals, event.total)
    : alertFor(arrivals.filter((arrival) => isVip(arrival.email, vips)));
}

function alertFor(arrivals: readonly Arrival[], total = arrivals.length): MailAlert | null {
  const first = arrivals[0];
  if (!first) return null;
  const others = Math.max(total, arrivals.length) - 1;
  const oneThread = arrivals.every((arrival) => arrival.threadId === first.threadId);
  return {
    title: others > 0 ? `${first.name} and ${others.toLocaleString()} more` : first.name,
    body: first.subject || "(no subject)",
    tag: first.messageId,
    threadId: others === 0 || (oneThread && others < arrivals.length) ? first.threadId : null,
  };
}

function isVip(email: string, vips: readonly string[]): boolean {
  const address = email.toLowerCase();
  return vips.some((vip) => {
    const pattern = vip.toLowerCase().trim();
    if (!pattern) return false;
    return pattern.startsWith("@") ? address.endsWith(pattern) : address === pattern;
  });
}
