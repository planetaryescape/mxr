import { useMutation, useQuery } from "@tanstack/react-query";
import { createFileRoute, Link, useParams } from "@tanstack/react-router";
import { FileText } from "lucide-react";
import type { ReactNode } from "react";
import { toast } from "sonner";

import { Page } from "@/components/Page";
import { PageError, PageSkeleton } from "@/components/PageParts";
import { BriefingPanel } from "@/components/right-rail/BriefingPanel";
import { extractSenderProfile } from "@/components/right-rail/railPayloads";
import { SenderProfilePanel } from "@/components/right-rail/SenderProfilePanel";
import { Button } from "@/components/ui/button";
import { fetchAccounts } from "@/features/accounts/api";
import { usualAccountId } from "@/features/accounts/usualAccount";
import { useLlmStatus } from "@/features/llm/useLlmStatus";
import { fetchSenderProfile, getRecipientBriefing } from "@/features/mailbox/api";
import { useUiPrefs } from "@/state/uiPrefsStore";

export const Route = createFileRoute("/sender/$address")({
  component: SenderPage,
});

function SenderPage() {
  const { address } = useParams({ from: "/sender/$address" });
  const llm = useLlmStatus();
  const scope = useUiPrefs((s) => s.accountScope);
  const accounts = useQuery({ queryKey: ["accounts"], queryFn: fetchAccounts });
  const accountId = usualAccountId(accounts.data?.accounts, scope) ?? "";
  const profile = useQuery({
    queryKey: ["sender-profile", accountId, address],
    queryFn: () => fetchSenderProfile({ accountId, email: address }),
    enabled: Boolean(accountId && address),
  });
  const summary = useMutation({
    mutationFn: () => getRecipientBriefing({ accountId, email: address }),
    onError: (error) => toast.error("Couldn't write a summary", { description: error.message }),
  });
  const sender = extractSenderProfile(profile.data);
  const name = sender?.display_name?.trim() || address;

  let content: ReactNode;
  if (accounts.isPending) {
    content = <PageSkeleton label="Loading the sender" rows={4} />;
  } else if (accounts.isError) {
    content = (
      <PageError
        title="Couldn't load your accounts"
        error={accounts.error}
        onRetry={() => void accounts.refetch()}
      />
    );
  } else if (!accountId) {
    content = (
      <>
        <p className="type-body text-text-2">Add an account to see your mail with this person.</p>
        <Button asChild variant="outline" size="sm" className="mt-3">
          <Link to="/onboarding">Add an account</Link>
        </Button>
      </>
    );
  } else if (profile.isPending) {
    content = <PageSkeleton label="Loading the sender" rows={4} />;
  } else if (profile.isError) {
    content = (
      <PageError
        title="Couldn't load this sender"
        error={profile.error}
        onRetry={() => void profile.refetch()}
      />
    );
  } else {
    content = (
      <div className="space-y-6">
        {summary.data ? <BriefingPanel payload={summary.data} /> : null}
        <SenderProfilePanel page payload={profile.data} onResolved={() => profile.refetch()} />
      </div>
    );
  }

  return (
    <Page
      title={name}
      description={name === address ? undefined : address}
      width="narrow"
      primary={
        sender && llm.enabled ? (
          <Button
            size="sm"
            variant="outline"
            disabled={summary.isPending}
            onClick={() => summary.mutate()}
          >
            <FileText className="size-3.5" aria-hidden />
            {summary.isPending ? "Writing…" : "Write a summary"}
          </Button>
        ) : undefined
      }
    >
      {content}
    </Page>
  );
}
