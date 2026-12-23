import { useMutation, useQuery } from "@tanstack/react-query";
import { createFileRoute, Link, useParams } from "@tanstack/react-router";
import { FileText } from "lucide-react";
import { toast } from "sonner";

import { fetchAccounts } from "@/features/accounts/api";
import {
  fetchSenderProfile,
  getRecipientBriefing,
  type ThreadBriefing,
} from "@/features/mailbox/api";
import { Page } from "@/components/Page";
import { PageError, PageSkeleton } from "@/components/PageParts";
import { SenderProfilePanel } from "@/components/right-rail/SenderProfilePanel";
import { Button } from "@/components/ui/button";

export const Route = createFileRoute("/sender/$address")({
  component: SenderProfilePage,
});

function SenderProfilePage() {
  const { address } = useParams({ from: "/sender/$address" });
  const accounts = useQuery({ queryKey: ["accounts"], queryFn: fetchAccounts });
  const accountId = accounts.data?.accounts[0]?.account_id ?? "";
  const profile = useQuery({
    queryKey: ["sender-profile", accountId, address],
    queryFn: () => fetchSenderProfile({ accountId, email: address }),
    enabled: Boolean(accountId && address),
  });
  const briefing = useMutation({
    mutationFn: () => getRecipientBriefing({ accountId, email: address }),
    onError: (error) => toast.error("Briefing failed", { description: error.message }),
  });

  if (accounts.isPending) {
    return (
      <Page eyebrow="Sender profile" title={address}>
        <PageSkeleton label="Loading account" rows={3} />
      </Page>
    );
  }

  if (accounts.isError) {
    return (
      <Page eyebrow="Sender profile" title={address}>
        <PageError
          title="Accounts unavailable"
          error={accounts.error}
          onRetry={() => void accounts.refetch()}
        />
      </Page>
    );
  }

  if (!accountId)
    return (
      <Page eyebrow="Sender profile" title={address}>
        <p className="type-body text-text-2">Add an account before opening a sender profile.</p>
        <div className="mt-3">
          <Button asChild variant="outline" size="sm">
            <Link to="/onboarding">Add an account</Link>
          </Button>
        </div>
      </Page>
    );

  const briefingResult: ThreadBriefing | undefined = briefing.data?.briefing;

  return (
    <Page
      eyebrow="Sender profile"
      title={address}
      description="What your mail says about this sender."
      primary={
        <Button size="sm" disabled={briefing.isPending} onClick={() => briefing.mutate()}>
          <FileText className="size-3" />
          {briefing.isPending ? "Briefing…" : "Recipient briefing"}
        </Button>
      }
      className="space-y-4"
    >
      {briefingResult ? (
        <section className="space-y-2 rounded-md border border-border bg-muted/30 p-4">
          <h2 className="text-sm font-semibold">Recipient briefing</h2>
          <p className="whitespace-pre-wrap break-words text-xs leading-relaxed text-foreground">
            {briefingResult.body_markdown.trim() || "No briefing content."}
          </p>
        </section>
      ) : null}

      {profile.isLoading ? (
        <PageSkeleton rows={4} label="Loading the sender" />
      ) : profile.isError ? (
        <PageError
          title="Couldn't load this sender"
          error={profile.error}
          onRetry={() => void profile.refetch()}
        />
      ) : (
        <SenderProfilePanel payload={profile.data} onResolved={() => profile.refetch()} />
      )}
    </Page>
  );
}
