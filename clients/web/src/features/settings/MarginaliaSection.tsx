import { ActionKey } from "@/components/ActionKey";
import { Details } from "@/components/Details";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";
import { toast } from "sonner";

import { Field, SettingNote, SettingRow } from "./settingsParts";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  MARGINALIA_KEY,
  setMarginaliaConnection,
  syncMarginaliaHighlights,
  useMarginaliaStatus,
} from "@/features/reading/api";
import { refreshReading } from "@/features/reading/readingVerbs";

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export function MarginaliaSection() {
  const qc = useQueryClient();
  const status = useMarginaliaStatus();
  const [url, setUrl] = useState("");
  const [token, setToken] = useState("");
  const connection = useMutation({
    mutationFn: setMarginaliaConnection,
    onSuccess: (next) => {
      qc.setQueryData(MARGINALIA_KEY, next);
      setToken("");
      toast.success(next.connected ? "Marginalia connected" : "Marginalia disconnected");
    },
    onError: (error) => {
      setToken("");
      toast.error("Couldn't connect Marginalia", { description: errorText(error) });
    },
  });
  const sync = useMutation({
    mutationFn: () => syncMarginaliaHighlights(),
    onSuccess: async (result) => {
      toast.success(
        `Read highlights on ${result.items} item${result.items === 1 ? "" : "s"}: ${result.added} new, ${result.removed} removed.`,
        { description: result.failed?.[0]?.error },
      );
      await refreshReading();
    },
    onError: (error) =>
      toast.error("Couldn't read highlights back", { description: errorText(error) }),
  });

  const connect = (event: FormEvent) => {
    event.preventDefault();
    if (!url.trim() || !token.trim()) return;
    connection.mutate({ url: url.trim(), token: token.trim() });
  };

  const current = status.data;
  return (
    <div>
      <SettingNote className="mb-5">
        Marginalia is a separate reading app. Open a newsletter there{" "}
        <ActionKey id="reading.marginalia" /> and your highlights come back here. Nothing is sent
        until you open one.
      </SettingNote>
      {current?.connected ? (
        <>
          <SettingRow
            label="Connected"
            description={`${current.url ?? ""} · ${current.sent} item${current.sent === 1 ? "" : "s"} sent`}
          >
            <div className="flex flex-wrap gap-2">
              <Button
                size="sm"
                variant="outline"
                disabled={sync.isPending}
                onClick={() => sync.mutate()}
              >
                {sync.isPending ? "Fetching…" : "Fetch highlights"}
              </Button>
              <Button
                size="sm"
                variant="outline"
                disabled={connection.isPending}
                onClick={() => connection.mutate(null)}
              >
                Disconnect
              </Button>
            </div>
          </SettingRow>
          <SettingNote className="mt-3">
            If you disconnect, items already sent stay in Marginalia.
          </SettingNote>
        </>
      ) : (
        <form className="max-w-md space-y-5" onSubmit={connect}>
          <Field label="Marginalia address" htmlFor="marginalia-url">
            <Input
              id="marginalia-url"
              type="url"
              inputMode="url"
              autoComplete="url"
              placeholder="https://reader.example.com"
              className="h-8 text-sm"
              value={url}
              onChange={(event) => setUrl(event.target.value)}
            />
          </Field>
          <Field
            label="Marginalia key"
            htmlFor="marginalia-token"
            hint="In Marginalia, open Account, then Connected apps, and create one."
          >
            <Input
              id="marginalia-token"
              type="password"
              autoComplete="off"
              spellCheck={false}
              placeholder="mrg_…"
              className="h-8 font-mono text-sm"
              value={token}
              onChange={(event) => setToken(event.target.value)}
            />
          </Field>
          <Button
            type="submit"
            size="sm"
            disabled={connection.isPending || !url.trim() || !token.trim()}
          >
            {connection.isPending ? "Checking…" : "Connect"}
          </Button>
          <Details>
            <SettingNote>
              mxr checks the key with Marginalia, then keeps it in the secrets file on the computer
              that runs mxr.
            </SettingNote>
          </Details>
        </form>
      )}
    </div>
  );
}
