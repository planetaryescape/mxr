import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { toast } from "sonner";

import {
  ConfirmDelete,
  Field,
  SelectSetting,
  SettingGroup,
  SettingItem,
  SettingItems,
  SettingNote,
} from "./settingsParts";
import { mxr } from "@/api/client";
import { PageSkeleton } from "@/components/PageParts";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { fetchAccounts, setDefaultAccount } from "@/features/accounts/api";
import { useUiPrefs, type ComposeEditor, type UndoSendSeconds } from "@/state/uiPrefsStore";

export function ComposeSettingsSection() {
  const qc = useQueryClient();
  const composeEditor = useUiPrefs((state) => state.composeEditor);
  const setComposeEditor = useUiPrefs((state) => state.setComposeEditor);
  const undoSendSeconds = useUiPrefs((state) => state.undoSendSeconds);
  const setUndoSendSeconds = useUiPrefs((state) => state.setUndoSendSeconds);
  const accounts = useQuery({
    queryKey: ["accounts"],
    queryFn: fetchAccounts,
    staleTime: 60_000,
  });
  const signatures = useQuery({
    queryKey: ["signatures"],
    queryFn: fetchSignatures,
    staleTime: 60_000,
  });
  const defaults = useQuery({
    queryKey: ["signature-defaults"],
    queryFn: fetchSignatureDefaults,
    staleTime: 60_000,
  });
  const llmConfig = useQuery({
    queryKey: ["llm-config"],
    queryFn: () => mxr().get("/api/v1/platform/llm/config"),
  });
  const composeModels = useQuery({
    queryKey: ["compose-models"],
    queryFn: () => mxr().get("/api/v1/mail/compose/models"),
  });
  const saveComposeModel = useMutation({
    mutationFn: (model: string) => {
      const config = llmConfig.data?.config;
      if (!config) throw new Error("These settings have not loaded yet");
      return mxr().post("/api/v1/platform/llm/config", {
        body: { ...config, compose_model: model },
      });
    },
    onSuccess: () => {
      toast.success("Saved");
      void qc.invalidateQueries({ queryKey: ["llm-config"] });
      void qc.invalidateQueries({ queryKey: ["compose-models"] });
    },
    onError: (error) =>
      toast.error("Couldn't save that", {
        description: error.message,
      }),
  });
  const [signatureName, setSignatureName] = useState("");
  const [signatureBody, setSignatureBody] = useState("");
  const makeDefault = useMutation({
    mutationFn: (key: string) => setDefaultAccount(key),
    onSuccess: () => {
      toast.success("Default account updated");
      void qc.invalidateQueries({ queryKey: ["accounts"] });
    },
    onError: (error) =>
      toast.error("Couldn't change the default account", {
        description: error.message,
      }),
  });
  const save = useMutation({
    mutationFn: () => saveSignature(signatureName.trim(), signatureBody),
    onSuccess: () => {
      toast.success("Signature saved");
      setSignatureName("");
      setSignatureBody("");
      void qc.invalidateQueries({ queryKey: ["signatures"] });
    },
    onError: (error) => toast.error("Couldn't save the signature", { description: error.message }),
  });
  const remove = useMutation({
    mutationFn: deleteSignature,
    onSuccess: () => {
      toast.success("Signature deleted");
      void qc.invalidateQueries({ queryKey: ["signatures"] });
      void qc.invalidateQueries({ queryKey: ["signature-defaults"] });
    },
    onError: (error) =>
      toast.error("Couldn't delete the signature", { description: error.message }),
  });
  const setDefaultSignature = useMutation({
    mutationFn: setSignatureDefault,
    onSuccess: () => {
      toast.success("Signature updated");
      void qc.invalidateQueries({ queryKey: ["signature-defaults"] });
    },
    onError: (error) =>
      toast.error("Couldn't change the signature", { description: error.message }),
  });

  const rows = accounts.data?.accounts ?? [];
  const signatureRows = signatures.data?.signatures ?? [];
  const defaultRows = defaults.data?.defaults ?? [];

  const defaultAccount = rows.find((account) => account.is_default);
  const usedFor = (name: string, kind: "new" | "reply") =>
    defaultRows.some((item) => item.signature.name === name && item.kind === kind);

  return (
    <>
      <SelectSetting<ComposeEditor>
        label="Editor"
        description="How you type a message."
        value={composeEditor}
        options={[
          { value: "markdown", label: "Plain text" },
          { value: "tiptap", label: "Rich text" },
          { value: "codemirror-vim", label: "Vim keys" },
        ]}
        onChange={setComposeEditor}
      />
      <SelectSetting
        label="Time to undo a send"
        description="How long mxr waits before a message leaves."
        value={String(undoSendSeconds)}
        options={[
          { value: "0", label: "Send at once" },
          { value: "5", label: "5 seconds" },
          { value: "10", label: "10 seconds" },
          { value: "30", label: "30 seconds" },
        ]}
        onChange={(value) => setUndoSendSeconds(Number(value) as UndoSendSeconds)}
      />
      {rows.length > 0 ? (
        <SelectSetting
          label="Default account"
          description="New messages start from this address. You can change it in any message."
          value={defaultAccount ? (defaultAccount.key ?? defaultAccount.account_id) : ""}
          options={rows.map((account) => ({
            value: account.key ?? account.account_id,
            label: account.email,
          }))}
          onChange={(key) => makeDefault.mutate(key)}
        />
      ) : null}
      <SelectSetting
        label="Draft with"
        description="What writes a first draft when you ask for one. You can change it in any message."
        value={llmConfig.data?.config?.compose_model || "__default"}
        options={[
          { value: "__default", label: "Same as summaries" },
          ...(composeModels.data?.models?.choices ?? [])
            .filter((choice) => choice.available)
            .map((choice) => ({ value: choice.id, label: choice.label })),
        ]}
        onChange={(model) => saveComposeModel.mutate(model === "__default" ? "" : model)}
      />

      <SettingGroup
        label="Signatures"
        description="The same signatures work everywhere you use mxr."
      >
        {signatures.isLoading ? (
          <PageSkeleton rows={2} label="Loading signatures" />
        ) : signatureRows.length === 0 ? (
          <SettingNote className="py-3">Signatures you save below appear here.</SettingNote>
        ) : (
          <SettingItems label="Signatures">
            {signatureRows.map((signature) => {
              const uses = [
                usedFor(signature.name, "new") ? "new messages" : null,
                usedFor(signature.name, "reply") ? "replies" : null,
              ].filter(Boolean);
              return (
                <SettingItem
                  key={signature.id}
                  title={signature.name}
                  meta={
                    <>
                      <span className="block whitespace-pre-wrap">{signature.body}</span>
                      {uses.length > 0 ? (
                        <span className="mt-1 block text-text-1">
                          Used for {uses.join(" and ")}
                        </span>
                      ) : null}
                    </>
                  }
                  actions={
                    <>
                      {(["new", "reply"] as const)
                        .filter((kind) => !usedFor(signature.name, kind))
                        .map((kind) => (
                          <Button
                            key={kind}
                            variant="outline"
                            size="sm"
                            disabled={setDefaultSignature.isPending}
                            aria-label={`Use ${signature.name} for ${kind === "new" ? "new messages" : "replies"}`}
                            onClick={() =>
                              setDefaultSignature.mutate({ name: signature.name, kind })
                            }
                          >
                            {kind === "new" ? "Use for new messages" : "Use for replies"}
                          </Button>
                        ))}
                      <ConfirmDelete
                        what={`signature ${signature.name}`}
                        description="New drafts stop using it. Drafts that already contain it keep their text."
                        disabled={remove.isPending}
                        onConfirm={() => remove.mutate(signature.name)}
                      />
                    </>
                  }
                />
              );
            })}
          </SettingItems>
        )}
      </SettingGroup>
      <SettingGroup label="Add a signature">
        <form
          className="grid gap-4 py-3"
          onSubmit={(event) => {
            event.preventDefault();
            if (signatureName.trim() && signatureBody.trim()) save.mutate();
          }}
        >
          <Field label="Name" htmlFor="signature-name">
            <Input
              id="signature-name"
              autoComplete="off"
              value={signatureName}
              onChange={(event) => setSignatureName(event.target.value)}
              placeholder="Work"
              className="h-8 max-w-60 text-sm"
            />
          </Field>
          <Field label="Text" htmlFor="signature-body">
            <Textarea
              id="signature-body"
              value={signatureBody}
              onChange={(event) => setSignatureBody(event.target.value)}
              className="min-h-24 text-sm"
              placeholder={"Best,\nYou"}
            />
          </Field>
          <div>
            <Button
              type="submit"
              size="sm"
              disabled={!signatureName.trim() || !signatureBody.trim() || save.isPending}
            >
              Save signature
            </Button>
          </div>
        </form>
      </SettingGroup>
    </>
  );
}

function fetchSignatures() {
  return mxr().get("/api/v1/mail/signatures");
}

function fetchSignatureDefaults() {
  return mxr().get("/api/v1/mail/signature-defaults");
}

function saveSignature(name: string, body: string) {
  return mxr().post("/api/v1/mail/signatures", { body: { name, body } });
}

function deleteSignature(name: string) {
  return mxr().del("/api/v1/mail/signatures/{name}", {
    params: { path: { name } },
  });
}

function setSignatureDefault(input: { name: string; kind: "new" | "reply" }) {
  return mxr().post("/api/v1/mail/signatures/default", { body: input });
}
