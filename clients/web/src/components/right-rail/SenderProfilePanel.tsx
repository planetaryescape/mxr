import { useMutation, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { Paperclip, UserSearch } from "lucide-react";
import type { ReactNode } from "react";
import { toast } from "sonner";

import { FactList } from "@/components/PageParts";
import { SectionHeading } from "@/components/SectionHeading";
import { Button } from "@/components/ui/button";
import { resolveCommitment } from "@/features/mailbox/api";
import { showResolvedToast } from "@/features/promises/resolvedToast";
import { formatWhen } from "@/lib/format";
import { useModals } from "@/state/modalStore";

import { PromiseList } from "./PromiseList";
import {
  extractSenderProfile,
  removeCommitmentFromSenderPayload,
  type SenderEmailReference,
} from "./railPayloads";
import { senderFacts, toneFacts } from "./senderFacts";

export function SenderProfilePanel({
  payload,
  onResolved,
  page = false,
}: {
  payload: unknown;
  onResolved?: () => Promise<unknown>;
  page?: boolean;
}) {
  const queryClient = useQueryClient();
  const openRail = useModals((state) => state.openRightRail);
  const refreshThread = () => queryClient.invalidateQueries({ queryKey: ["thread"] });
  const finish = useMutation({
    mutationFn: resolveCommitment,
    onSuccess: async (_result, id) => {
      if (onResolved) await onResolved();
      else openRail("sender-profile", removeCommitmentFromSenderPayload(payload, id));
      void refreshThread();
      showResolvedToast("Promise marked done", id, async () => {
        if (onResolved) await onResolved();
        else openRail("sender-profile", payload);
        return refreshThread();
      });
    },
    onError: (error) => toast.error("Couldn't mark it done", { description: error.message }),
  });

  const profile = extractSenderProfile(payload);
  if (!profile) {
    return (
      <p className="type-body text-text-2">
        No history for this address yet. New mail can take a few minutes to show here.
      </p>
    );
  }

  const name = profile.display_name?.trim() || profile.email;
  const relationship = profile.relationship;
  const summary = relationship?.summary?.text.trim();
  const topics = relationship?.summary?.known_topics ?? [];
  const promises = relationship?.open_commitments ?? [];
  const openThread = currentThreadIdFromPath();
  const emails = (profile.recent_messages ?? []).filter((email) => email.thread_id !== openThread);
  const facts = [
    ...senderFacts(profile),
    ...(relationship?.style ? toneFacts(relationship.style) : []),
  ];

  return (
    <div className="space-y-6 text-text-1">
      <div className="flex flex-wrap items-start justify-between gap-x-4 gap-y-2">
        <div className="min-w-0">
          {page ? null : <h3 className="type-heading break-words">{name}</h3>}
          {page || name === profile.email ? null : (
            <p className="type-meta break-all text-text-2">{profile.email}</p>
          )}
          {profile.is_list_sender ? <p className="type-meta text-text-2">Mailing list</p> : null}
        </div>
        <Button
          size="sm"
          variant="ghost"
          onClick={() =>
            openRail("whois", { entity: profile.email, accountId: profile.account_id })
          }
        >
          <UserSearch className="size-3.5" aria-hidden />
          Who is this?
        </Button>
      </div>

      {summary ? <p className="type-body max-w-[65ch] text-pretty">{summary}</p> : null}

      {topics.length > 0 ? (
        <Section page={page} title="You talk about">
          <p className="type-body max-w-[65ch] text-text-2">{topics.slice(0, 12).join(", ")}</p>
        </Section>
      ) : null}

      {promises.length > 0 ? (
        <Section page={page} title="Promises" count={promises.length}>
          <PromiseList
            promises={promises}
            theirName={name}
            busy={finish.isPending}
            onDone={(id) => finish.mutate(id)}
          />
        </Section>
      ) : null}

      <Section page={page} title="Your mail with them">
        <FactList columns={page ? 2 : 1} facts={facts} />
      </Section>

      {emails.length > 0 ? (
        <Section page={page} title={openThread ? "Other emails" : "Recent emails"}>
          <ul className="-mx-3">
            {emails.slice(0, 8).map((email) => (
              <EmailLink key={email.message_id} email={email} />
            ))}
          </ul>
        </Section>
      ) : null}
    </div>
  );
}

function Section({
  page,
  title,
  count,
  children,
}: {
  page: boolean;
  title: string;
  count?: number;
  children: ReactNode;
}) {
  return (
    <section>
      <SectionHeading as={page ? "h2" : "h4"} count={count} className="mb-1.5">
        {title}
      </SectionHeading>
      {children}
    </section>
  );
}

function EmailLink({ email }: { email: SenderEmailReference }) {
  return (
    <li>
      <Link
        to="/m/$mailbox/$threadId"
        params={{ mailbox: "archive", threadId: email.thread_id }}
        className="block rounded-lg px-3 py-2 outline-none hover:bg-ink-lamp focus-visible:ring-2 focus-visible:ring-signal"
      >
        <span className="flex items-baseline gap-3">
          <span className="type-body min-w-0 flex-1 truncate text-text-1">
            {email.subject.trim() || "(no subject)"}
          </span>
          <span className="type-meta flex shrink-0 items-center gap-1.5 text-text-3">
            {email.has_attachments ? (
              <Paperclip className="size-3" role="img" aria-label="Has attachments" />
            ) : null}
            {formatWhen(email.date)}
          </span>
        </span>
        {email.snippet ? (
          <span className="type-meta block truncate text-text-2">{email.snippet}</span>
        ) : null}
      </Link>
    </li>
  );
}

function currentThreadIdFromPath(): string | null {
  const parts = window.location.pathname.split("/").filter(Boolean);
  return parts[0] === "m" && parts.length >= 3 ? (parts.at(-1) ?? null) : null;
}
