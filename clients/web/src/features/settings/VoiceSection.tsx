import { useMutation, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { toast } from "sonner";

import { SettingRow } from "./settingsParts";
import { BridgeRequestError, mxr } from "@/api/client";
import { Details } from "@/components/Details";
import { FactList, PageEmpty, PageError, PageSkeleton } from "@/components/PageParts";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { fetchAccounts } from "@/features/accounts/api";
import { formatRelative, plural } from "@/lib/format";
import { useHeldPending } from "@/hooks/useDelayedPending";

function fetchVoice(accountId: string) {
  return mxr().get("/api/v1/platform/voice", {
    params: { query: { account_id: accountId } },
  });
}

function rebuildVoice(accountId: string) {
  return mxr().post("/api/v1/platform/voice/rebuild", {
    params: { query: { account_id: accountId } },
  });
}

export function VoiceSection() {
  const accounts = useQuery({ queryKey: ["accounts"], queryFn: fetchAccounts });
  const [picked, setPicked] = useState<string | null>(null);
  const accountId = picked ?? accounts.data?.accounts[0]?.account_id ?? null;
  const voice = useQuery({
    queryKey: ["user-voice", accountId],
    queryFn: () => fetchVoice(accountId ?? ""),
    enabled: Boolean(accountId),
    retry: false,
  });
  const voiceHeld = useHeldPending(voice.isPending);
  const rebuild = useMutation({
    mutationFn: () => rebuildVoice(accountId ?? ""),
    onSuccess: () => {
      toast.success("Your writing style is up to date");
      void voice.refetch();
    },
    onError: (error) =>
      toast.error("Couldn't learn your writing style", { description: error.message }),
  });
  const profile = voice.data?.profile;
  const relearn = (
    <Button
      variant="outline"
      size="sm"
      disabled={!accountId || rebuild.isPending}
      onClick={() => rebuild.mutate()}
    >
      {rebuild.isPending ? "Reading your sent mail…" : "Learn from my sent mail"}
    </Button>
  );

  const choices = accounts.data?.accounts ?? [];

  return (
    <>
      <SettingRow
        label="Learned from"
        description="mxr reads the mail you sent from this account. Each account has its own style."
      >
        {choices.length > 1 ? (
          <Select value={accountId ?? ""} onValueChange={setPicked}>
            <SelectTrigger className="h-8 w-56 text-sm" aria-label="Learned from">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {choices.map((account) => (
                <SelectItem key={account.account_id} value={account.account_id} className="text-sm">
                  {account.email}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        ) : (
          <span className="type-body text-text-2">{choices[0]?.email ?? ""}</span>
        )}
      </SettingRow>
      {!accountId ? null : voice.isPending || voiceHeld ? (
        <PageSkeleton rows={3} label="Loading your writing style" />
      ) : profile ? (
        <>
          <SettingRow label="Tone">
            <span className="type-body text-text-2">{tone(profile.formality_score)}</span>
          </SettingRow>
          <SettingRow label="Sentence length">
            <span className="type-body text-text-2">
              About {plural(Math.round(profile.avg_sentence_len), "word")}
            </span>
          </SettingRow>
          <SettingRow
            label="Last updated"
            description={`From ${plural(profile.msg_count_used, "message")} you sent.`}
          >
            <span className="type-body text-text-2">{formatRelative(profile.computed_at)}</span>
          </SettingRow>
          <div className="mt-4 flex flex-col items-start gap-4">
            {relearn}
            {(profile.register_modes ?? []).length > 0 ? (
              <Details>
                <FactList
                  columns={1}
                  facts={[
                    ["Formality score", profile.formality_score.toFixed(2)],
                    ...(profile.register_modes ?? []).map((mode): [string, string] => [
                      mode.register,
                      `${mode.formality_score.toFixed(2)}, ${mode.avg_sentence_len.toFixed(1)} words a sentence`,
                    ]),
                  ]}
                />
              </Details>
            ) : null}
          </div>
        </>
      ) : voice.isError && !isMissing(voice.error) ? (
        <div className="py-4">
          <PageError
            title="Couldn't load your writing style"
            error={voice.error}
            onRetry={() => void voice.refetch()}
          />
        </div>
      ) : (
        <div className="py-4">
          <PageEmpty
            title="Nothing learned yet"
            body="Your tone and sentence length appear here. mxr needs about 20 messages you sent."
            action={relearn}
          />
        </div>
      )}
    </>
  );
}

function isMissing(error: Error): boolean {
  return error instanceof BridgeRequestError && (error.status === 404 || error.status === 400);
}

function tone(score: number): string {
  return score >= 0.68 ? "Formal" : score <= 0.38 ? "Casual" : "Neither formal nor casual";
}
