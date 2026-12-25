import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";
import { toast } from "sonner";

import {
  ConfirmDelete,
  Field,
  SettingGroup,
  SettingItem,
  SettingItems,
  SettingNote,
} from "./settingsParts";
import { mxr } from "@/api/client";
import { PageError, PageSkeleton } from "@/components/PageParts";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { useHeldPending } from "@/hooks/useDelayedPending";

export function SnippetsSection() {
  const qc = useQueryClient();
  const snippets = useQuery({
    queryKey: ["snippets"],
    queryFn: () => mxr().get("/api/v1/mail/snippets"),
  });
  const snippetsHeld = useHeldPending(snippets.isPending);
  const [name, setName] = useState("");
  const [body, setBody] = useState("");
  const save = useMutation({
    mutationFn: () =>
      mxr().post("/api/v1/mail/snippets", {
        body: { name: name.trim(), body, vars: [] },
      }),
    onSuccess: () => {
      toast.success(`Saved ;${name.trim()}`);
      setName("");
      setBody("");
      void qc.invalidateQueries({ queryKey: ["snippets"] });
    },
    onError: (error) => toast.error("Snippet save failed", { description: error.message }),
  });
  const remove = useMutation({
    mutationFn: (snippet: string) =>
      mxr().del("/api/v1/mail/snippets/{name}", {
        params: { path: { name: snippet } },
      }),
    onSuccess: (_result, snippet) => {
      toast.success(`Deleted ;${snippet}`);
      void qc.invalidateQueries({ queryKey: ["snippets"] });
    },
    onError: (error) => toast.error("Snippet delete failed", { description: error.message }),
  });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (name.trim() && body.trim()) save.mutate();
  };
  const rows = snippets.data?.snippets ?? [];

  return (
    <>
      <SettingGroup label="Your snippets">
        {snippets.isPending || snippetsHeld ? (
          <PageSkeleton rows={3} label="Loading snippets" />
        ) : snippets.isError ? (
          <div className="py-3">
            <PageError
              title="Couldn't load your snippets"
              error={snippets.error}
              onRetry={() => void snippets.refetch()}
            />
          </div>
        ) : rows.length === 0 ? (
          <SettingNote className="py-3">
            Text you save below appears here, with the name you type to insert it.
          </SettingNote>
        ) : (
          <SettingItems label="Snippets">
            {rows.map((snippet) => (
              <SettingItem
                key={snippet.name}
                title={`;${snippet.name}`}
                meta={<span className="whitespace-pre-wrap">{snippet.body}</span>}
                actions={
                  <ConfirmDelete
                    what={`;${snippet.name}`}
                    description="It goes away everywhere you use mxr."
                    disabled={remove.isPending}
                    onConfirm={() => remove.mutate(snippet.name)}
                  />
                }
              />
            ))}
          </SettingItems>
        )}
      </SettingGroup>
      <SettingGroup label="Add a snippet">
        <form onSubmit={submit} className="grid gap-4 py-3">
          <Field label="Name" htmlFor="snippet-name" hint="Type ;thanks in a message to insert it.">
            <Input
              id="snippet-name"
              name="snippet-name"
              autoComplete="off"
              autoCapitalize="none"
              value={name}
              onChange={(event) => setName(event.target.value)}
              placeholder="thanks"
              className="h-8 max-w-60 text-sm"
            />
          </Field>
          <Field label="Text" htmlFor="snippet-body">
            <Textarea
              id="snippet-body"
              name="snippet-body"
              value={body}
              onChange={(event) => setBody(event.target.value)}
              className="min-h-24 text-sm"
              placeholder="Thanks for the quick reply."
            />
          </Field>
          <div>
            <Button
              type="submit"
              size="sm"
              disabled={!name.trim() || !body.trim() || save.isPending}
            >
              Save snippet
            </Button>
          </div>
        </form>
      </SettingGroup>
    </>
  );
}
