import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import { Button } from "@/components/ui/button";
import {
  imapAccountConfig,
  testAccount,
  upsertAccount,
  type ImapAccountInput,
} from "@/features/accounts/api";
import { operationFailure } from "@/features/accounts/connectionErrors";

import { ConnectionError, ExternalLink, NumberField, Text } from "./fields";
import { IMAP_PRESETS, type Provider } from "./providers";

export function MailServerSignIn({
  provider,
  initial,
  onConnected,
  onBack,
  onChooseProvider,
}: {
  provider: Provider;
  initial: ImapAccountInput;
  onConnected: () => void;
  onBack: () => void;
  onChooseProvider: () => void;
}) {
  const [draft, setDraft] = useState(initial);
  const preset = IMAP_PRESETS[provider];
  const serversKnown = Boolean(initial.imapHost && initial.smtpHost);
  const save = useMutation({
    mutationFn: async () => {
      const config = imapAccountConfig(draft);
      const test = await testAccount(config);
      if (!test.result.ok) throw new Error(operationFailure(test.result));
      const saved = await upsertAccount(config);
      if (!saved.result.ok) throw new Error(operationFailure(saved.result));
    },
    onSuccess: onConnected,
  });
  const servers = <ServerFields draft={draft} onChange={setDraft} />;

  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        save.mutate();
      }}
    >
      {preset ? (
        <>
          <ol className="list-decimal space-y-1 pl-4 text-sm text-muted-foreground">
            {preset.instructions.map((line) => (
              <li key={line}>{line}</li>
            ))}
          </ol>
          <p className="mt-2 text-sm text-muted-foreground">
            <ExternalLink href={preset.helpUrl}>{preset.helpLinkText}</ExternalLink>
          </p>
        </>
      ) : (
        <p className="max-w-[60ch] text-sm text-muted-foreground">
          {serversKnown
            ? "mxr found your mail servers. Enter your password to connect."
            : "Enter the mail servers your provider lists. Its help pages call them IMAP and SMTP settings."}
        </p>
      )}
      <div className="mt-5 grid max-w-md gap-3">
        <Text label="Email address" autoComplete="username" readOnly value={draft.email} />
        <Text
          label={preset ? "App-specific password" : "Password"}
          type="password"
          required
          autoComplete="current-password"
          hint={
            preset
              ? undefined
              : "If you sign in with a second step, your provider may need an app password here."
          }
          value={draft.password}
          onChange={(password) => setDraft({ ...draft, password })}
        />
      </div>
      {serversKnown ? (
        <details
          className="mt-4 max-w-md rounded-md border border-border px-3 py-2 text-xs"
          onInvalidCapture={(event) => {
            event.currentTarget.open = true;
          }}
        >
          <summary className="cursor-pointer text-muted-foreground">
            Server settings: {draft.imapHost} and {draft.smtpHost}
          </summary>
          {servers}
        </details>
      ) : (
        <div className="max-w-md">{servers}</div>
      )}
      {save.error ? <ConnectionError raw={save.error.message} /> : null}
      <div className="mt-4 flex flex-wrap gap-2">
        <Button type="submit" size="sm" disabled={save.isPending}>
          {save.isPending ? "Connecting…" : "Connect"}
        </Button>
        <Button variant="ghost" size="sm" disabled={save.isPending} onClick={onBack}>
          Back
        </Button>
        <Button variant="ghost" size="sm" disabled={save.isPending} onClick={onChooseProvider}>
          Choose a different provider
        </Button>
      </div>
    </form>
  );
}

function ServerFields({
  draft,
  onChange,
}: {
  draft: ImapAccountInput;
  onChange: (draft: ImapAccountInput) => void;
}) {
  return (
    <>
      <fieldset className="mt-3 grid min-w-0 gap-3 sm:grid-cols-2">
        <legend className="col-span-full mb-1 text-xs font-medium">Incoming mail (IMAP)</legend>
        <Text
          label="IMAP host"
          hint="Usually imap.yourprovider.com"
          required
          value={draft.imapHost}
          onChange={(imapHost) => onChange({ ...draft, imapHost })}
        />
        <NumberField
          label="IMAP port"
          value={draft.imapPort}
          onChange={(imapPort) => onChange({ ...draft, imapPort, imapTlsMode: undefined })}
        />
        <Text
          label="IMAP username"
          value={draft.imapUsername}
          onChange={(imapUsername) => onChange({ ...draft, imapUsername })}
        />
        <NumberField
          label="IMAP max connections"
          value={draft.imapMaxConnections}
          onChange={(imapMaxConnections) => onChange({ ...draft, imapMaxConnections })}
        />
      </fieldset>
      <fieldset className="mt-4 grid min-w-0 gap-3 sm:grid-cols-2">
        <legend className="col-span-full mb-1 text-xs font-medium">Outgoing mail (SMTP)</legend>
        <Text
          label="SMTP host"
          hint="Usually smtp.yourprovider.com"
          required
          value={draft.smtpHost}
          onChange={(smtpHost) => onChange({ ...draft, smtpHost })}
        />
        <NumberField
          label="SMTP port"
          value={draft.smtpPort}
          onChange={(smtpPort) => onChange({ ...draft, smtpPort, smtpTlsMode: undefined })}
        />
        <Text
          label="SMTP username"
          value={draft.smtpUsername}
          onChange={(smtpUsername) => onChange({ ...draft, smtpUsername })}
        />
        <Text
          label="SMTP password (if different)"
          type="password"
          autoComplete="off"
          value={draft.smtpPassword}
          onChange={(smtpPassword) => onChange({ ...draft, smtpPassword })}
        />
      </fieldset>
    </>
  );
}
