import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { Building2, Check, CheckCircle2, Cloud, Copy, Mail, Server } from "lucide-react";
import { useEffect, useId, useState } from "react";
import { toast } from "sonner";

import {
  cancelAuthSession,
  completeAuthSession,
  fetchAuthSession,
  gmailAccountConfig,
  imapAccountConfig,
  outlookAccountConfig,
  outlookWorkAccountConfig,
  startAuthSession,
  testAccount,
  upsertAccount,
  type AccountConfig,
} from "@/features/accounts/api";
import { describeAuthSession, isTerminalAuthState } from "@/features/accounts/authSession";
import { Page } from "@/components/Page";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { plural } from "@/lib/format";
import { cn } from "@/lib/utils";
import { useConnectionStore } from "@/state/connectionStore";

type Provider = "gmail" | "outlook_work" | "outlook_personal" | "icloud" | "fastmail" | "imap";

interface ImapPreset {
  imapHost: string;
  imapPort: number;
  smtpHost: string;
  smtpPort: number;
  label: string;
  helpUrl?: string;
  helpLinkText?: string;
  instructions: string[];
}

const IMAP_PRESETS: Partial<Record<Provider, ImapPreset>> = {
  icloud: {
    imapHost: "imap.mail.me.com",
    imapPort: 993,
    smtpHost: "smtp.mail.me.com",
    smtpPort: 587,
    label: "iCloud Mail",
    helpUrl: "https://account.apple.com",
    helpLinkText: "Open account.apple.com",
    instructions: [
      "Sign in at account.apple.com with your Apple Account.",
      "Open Sign-In and Security, select App-Specific Passwords, and create a password named mxr.",
      "Paste that 16-character password below instead of your regular Apple password.",
    ],
  },
  fastmail: {
    imapHost: "imap.fastmail.com",
    imapPort: 993,
    smtpHost: "smtp.fastmail.com",
    smtpPort: 587,
    label: "Fastmail",
    helpUrl: "https://www.fastmail.help/hc/en-us/articles/360058752854-App-passwords",
    helpLinkText: "Open Fastmail app-password guide",
    instructions: [
      "Open Fastmail Settings, then Privacy & Security, then Connected apps & API tokens.",
      "Select Manage app passwords and access, then create an app password with IMAP and SMTP access.",
      "Paste that app password below instead of your regular Fastmail password.",
    ],
  },
};

function defaultImapUsername(provider: Provider, address: string): string {
  if (provider !== "icloud") return address;
  const lower = address.toLowerCase();
  if (lower.endsWith("@icloud.com") || lower.endsWith("@me.com") || lower.endsWith("@mac.com")) {
    const at = address.indexOf("@");
    return at > 0 ? address.slice(0, at) : address;
  }
  return address;
}

function isOauthProvider(provider: Provider): boolean {
  return provider === "gmail" || provider === "outlook_work" || provider === "outlook_personal";
}

export function OnboardingRoute() {
  const navigate = useNavigate();
  const qc = useQueryClient();
  const sync = useConnectionStore((state) => state.syncProgress);
  const [step, setStep] = useState<1 | 2 | 3 | 4>(1);
  const [provider, setProvider] = useState<Provider>("gmail");
  const [email, setEmail] = useState("");
  const [gmailClientId, setGmailClientId] = useState("");
  const [gmailClientSecret, setGmailClientSecret] = useState("");
  const [sessionId, setSessionId] = useState<string | null>(null);
  const [imap, setImap] = useState({
    name: "",
    email: "",
    imapHost: "",
    imapPort: 993,
    imapMaxConnections: 4,
    smtpHost: "",
    smtpPort: 587,
    username: "",
    imapUsername: "",
    smtpUsername: "",
    password: "",
    smtpPassword: "",
  });

  const authSession = useQuery({
    queryKey: ["auth-session", sessionId],
    queryFn: () => fetchAuthSession(sessionId ?? ""),
    enabled: Boolean(sessionId),
    refetchInterval: (query) => {
      const state = query.state.data?.session.state;
      if (state && isTerminalAuthState(state)) return false;
      const secs = query.state.data?.session.poll_interval_secs;
      return secs ? secs * 1000 : 1500;
    },
  });
  const startAuth = useMutation({
    mutationFn: ({ account, reauthorize }: { account: AccountConfig; reauthorize?: boolean }) =>
      startAuthSession(account, reauthorize),
    onSuccess: (result) => {
      setSessionId(result.session.session_id);
      setStep(3);
    },
    onError: (error) => toast.error("Sign-in could not start", { description: error.message }),
  });
  const cancelAuth = useMutation({
    mutationFn: () => cancelAuthSession(sessionId ?? ""),
    onSuccess: () => {
      setSessionId(null);
      setStep(2);
    },
    onError: (error) => toast.error("Cancel failed", { description: error.message }),
  });
  const completeAuth = useMutation({
    mutationFn: async () => {
      const response = await completeAuthSession(sessionId ?? "");
      if (response.session.state !== "authorized") {
        throw new Error(response.session.error || "Could not save the account");
      }
      return response;
    },
    onSuccess: () => {
      toast.success("Account connected");
      void qc.invalidateQueries({ queryKey: ["accounts"] });
      setStep(4);
    },
    onError: (error) => toast.error("Could not finish sign-in", { description: error.message }),
  });
  const saveImap = useMutation({
    mutationFn: async () => {
      const config = imapAccountConfig(imap);
      const test = await testAccount(config);
      if (!test.result.ok) {
        throw new Error(test.result.summary || "Could not connect to mail server");
      }
      const saved = await upsertAccount(config);
      if (!saved.result.ok) {
        throw new Error(saved.result.summary || "Could not save the account");
      }
      return saved;
    },
    onSuccess: () => {
      toast.success("Account connected");
      void qc.invalidateQueries({ queryKey: ["accounts"] });
      setStep(4);
    },
    onError: (error) => toast.error("Connection failed", { description: error.message }),
  });

  const session = authSession.data?.session;
  const providerLabel = providerTiles.find((tile) => tile.id === provider)?.label ?? provider;
  const preset = IMAP_PRESETS[provider];
  const signInUrl = session?.verification_uri ?? session?.auth_url;
  const authStatus = describeAuthSession(session, providerLabel);
  const customGmailPartial =
    provider === "gmail" && gmailClientId.trim().length > 0 !== gmailClientSecret.trim().length > 0;

  function handleContinue() {
    const trimmedEmail = email.trim();
    if (!trimmedEmail) return;
    if (provider === "gmail") {
      const hasCustom = gmailClientId.trim().length > 0 && gmailClientSecret.trim().length > 0;
      startAuth.mutate({
        account: gmailAccountConfig(
          trimmedEmail,
          hasCustom
            ? { clientId: gmailClientId.trim(), clientSecret: gmailClientSecret.trim() }
            : undefined,
        ),
        reauthorize: hasCustom,
      });
      return;
    }
    if (provider === "outlook_work") {
      startAuth.mutate({ account: outlookWorkAccountConfig(trimmedEmail) });
      return;
    }
    if (provider === "outlook_personal") {
      startAuth.mutate({ account: outlookAccountConfig(trimmedEmail) });
      return;
    }
    const chosenPreset = IMAP_PRESETS[provider];
    setImap({
      name: trimmedEmail,
      email: trimmedEmail,
      imapHost: chosenPreset?.imapHost ?? "",
      imapPort: chosenPreset?.imapPort ?? 993,
      imapMaxConnections: 4,
      smtpHost: chosenPreset?.smtpHost ?? "",
      smtpPort: chosenPreset?.smtpPort ?? 587,
      username: trimmedEmail,
      imapUsername: defaultImapUsername(provider, trimmedEmail),
      smtpUsername: trimmedEmail,
      password: "",
      smtpPassword: "",
    });
    setStep(3);
  }

  return (
    <Page
      eyebrow="Add an account"
      title={STEP_TITLES[step]}
      width="narrow"
      tabs={<StepIndicator step={step} />}
    >
      {step === 1 ? (
        <section>
          <p className="max-w-[60ch] text-sm leading-relaxed text-muted-foreground">
            mxr keeps a private copy of your email on this computer so search is instant and your
            messages stay readable offline. Connect an account to get started.
          </p>
          <Button className="mt-6" size="sm" onClick={() => setStep(2)}>
            Connect first account
          </Button>
        </section>
      ) : null}
      {step === 2 ? (
        <section>
          <div role="radiogroup" aria-label="Provider" className="grid gap-2 sm:grid-cols-3">
            {providerTiles.map((tile) => (
              <button
                key={tile.id}
                type="button"
                role="radio"
                aria-checked={provider === tile.id}
                disabled={startAuth.isPending}
                tabIndex={provider === tile.id ? 0 : -1}
                className={cn(
                  "rounded-md border p-3 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring",
                  provider === tile.id
                    ? "border-primary bg-primary-muted"
                    : "border-border hover:bg-muted/40",
                )}
                onClick={() => setProvider(tile.id)}
                onKeyDown={(event) => {
                  const direction =
                    event.key === "ArrowRight" || event.key === "ArrowDown"
                      ? 1
                      : event.key === "ArrowLeft" || event.key === "ArrowUp"
                        ? -1
                        : 0;
                  if (event.key !== "Home" && event.key !== "End" && direction === 0) return;
                  event.preventDefault();
                  const currentIndex = providerTiles.findIndex((option) => option.id === tile.id);
                  const nextIndex =
                    event.key === "Home"
                      ? 0
                      : event.key === "End"
                        ? providerTiles.length - 1
                        : (currentIndex + direction + providerTiles.length) % providerTiles.length;
                  setProvider(providerTiles[nextIndex]!.id);
                  const radios =
                    event.currentTarget.parentElement?.querySelectorAll<HTMLButtonElement>(
                      "[role='radio']",
                    );
                  radios?.[nextIndex]?.focus();
                }}
              >
                <tile.Icon className="mb-2 size-4 text-primary" />
                <div className="text-sm font-medium">{tile.label}</div>
                <div className="mt-0.5 text-2xs text-muted-foreground">{tile.description}</div>
              </button>
            ))}
          </div>
          <div className="mt-5 max-w-sm space-y-1">
            <Label htmlFor="onboarding-email" className="text-xs">
              Email address
            </Label>
            <Input
              id="onboarding-email"
              type="email"
              autoComplete="email"
              value={email}
              onChange={(event) => setEmail(event.target.value)}
              placeholder="you@example.com"
              className="h-8 text-sm"
            />
          </div>
          {provider === "gmail" ? (
            <div className="mt-4 max-w-md space-y-2">
              <div className="rounded-md border border-border bg-muted/30 px-3 py-2.5 text-xs text-muted-foreground">
                <p className="font-medium text-foreground">
                  Recommended: use your own Google OAuth client
                </p>
                <p className="mt-1">
                  Creating your own free Google OAuth client keeps quota and app access under your
                  own Google Cloud project. While your Google Cloud app is in Testing mode, Google
                  still shows a testing warning. If you leave the fields below blank, mxr uses its
                  bundled sign-in, which shows Google&apos;s unverified-app warning where you click
                  Advanced, Go to mxr (unsafe), and Continue.{" "}
                  <a
                    href="https://mxr.sh/getting-started/gmail-setup/"
                    target="_blank"
                    rel="noopener noreferrer"
                    className="underline hover:text-foreground"
                  >
                    Step-by-step setup guide
                  </a>
                </p>
              </div>
              <details className="rounded-md border border-border px-3 py-2 text-xs">
                <summary className="cursor-pointer text-muted-foreground">
                  Enter your own Google OAuth client (recommended)
                </summary>
                <div className="mt-3 space-y-3">
                  <Text
                    label="Google Client ID"
                    value={gmailClientId}
                    onChange={setGmailClientId}
                    hint="Paste your Google Desktop OAuth Client ID, or leave blank to use the bundled fallback."
                  />
                  <Text
                    label="Google Client Secret"
                    type="password"
                    value={gmailClientSecret}
                    onChange={setGmailClientSecret}
                  />
                  {customGmailPartial ? (
                    <p className="text-2xs text-destructive">
                      Enter both Client ID and Client Secret, or leave both blank.
                    </p>
                  ) : null}
                </div>
              </details>
            </div>
          ) : null}
          <Button
            className="mt-4"
            size="sm"
            disabled={!email.trim() || startAuth.isPending || customGmailPartial}
            onClick={handleContinue}
          >
            Continue
          </Button>
        </section>
      ) : null}
      {step === 3 && isOauthProvider(provider) ? (
        <section>
          {session?.user_code ? (
            <ol className="list-decimal space-y-1 pl-4 text-sm text-muted-foreground">
              <li>Copy the sign-in code below.</li>
              <li>Open {providerLabel} sign-in in your browser and enter the code.</li>
              <li>Return here and click Complete.</li>
            </ol>
          ) : (
            <p className="text-sm text-muted-foreground">
              Sign in to {providerLabel} in your browser and allow access. This page updates
              automatically when you finish.
            </p>
          )}
          {provider === "gmail" && !(gmailClientId.trim() && gmailClientSecret.trim()) ? (
            <div className="mt-3 rounded-md border border-border bg-muted/30 px-3 py-2.5 text-xs text-muted-foreground">
              <p className="font-medium text-foreground">
                Using the bundled Google sign-in? Expect an unverified-app warning:
              </p>
              <ol className="mt-1 list-decimal space-y-0.5 pl-4">
                <li>
                  When Google shows &ldquo;Google hasn&apos;t verified this app&rdquo;, click
                  Advanced.
                </li>
                <li>Click Go to mxr (unsafe) at the bottom of the screen.</li>
                <li>Accept the requested mail permissions and click Continue.</li>
              </ol>
            </div>
          ) : null}
          <div className="mt-5 border-y border-border py-5">
            {session?.user_code ? (
              <div className="mb-3 flex flex-wrap items-center gap-3">
                <div className="font-mono text-3xl tracking-widest text-primary">
                  {session.user_code}
                </div>
                <Button
                  variant="outline"
                  size="xs"
                  onClick={() => {
                    if (!navigator.clipboard) {
                      toast.error("Copy is unavailable in this browser");
                      return;
                    }
                    void navigator.clipboard
                      .writeText(session.user_code ?? "")
                      .then(() => toast.success("Code copied"))
                      .catch((error: Error) =>
                        toast.error("Copy failed", { description: error.message }),
                      );
                  }}
                >
                  <Copy className="size-3" />
                  Copy code
                </Button>
              </div>
            ) : null}
            <p
              role="status"
              className={cn(
                "text-sm",
                authStatus.tone === "error"
                  ? "text-destructive"
                  : authStatus.tone === "ready"
                    ? "text-success"
                    : "text-muted-foreground",
              )}
            >
              {authStatus.text}
            </p>
            {signInUrl && session && !isTerminalAuthState(session.state) ? (
              <div className="mt-4 flex flex-wrap items-center gap-2">
                <Button
                  size="sm"
                  onClick={() => window.open(signInUrl, "_blank", "noopener,noreferrer")}
                >
                  Open {providerLabel} sign-in
                </Button>
                <Button
                  variant="ghost"
                  size="sm"
                  onClick={() => {
                    navigator.clipboard
                      ?.writeText(signInUrl)
                      .then(() => toast.success("Sign-in link copied"))
                      .catch((error: Error) =>
                        toast.error("Copy failed", { description: error.message }),
                      );
                  }}
                >
                  Copy sign-in link
                </Button>
              </div>
            ) : null}
          </div>
          <div className="mt-4 flex gap-2">
            <Button
              size="sm"
              disabled={session?.state !== "authorized" || completeAuth.isPending}
              onClick={() => completeAuth.mutate()}
            >
              <CheckCircle2 className="size-3" />
              Complete
            </Button>
            <Button
              variant="ghost"
              size="sm"
              disabled={cancelAuth.isPending}
              onClick={() => (sessionId ? cancelAuth.mutate() : setStep(2))}
            >
              Cancel
            </Button>
          </div>
        </section>
      ) : null}
      {step === 3 && !isOauthProvider(provider) ? (
        <section>
          {preset ? (
            <>
              <ol className="list-decimal space-y-1 pl-4 text-sm text-muted-foreground">
                {preset.instructions.map((line) => (
                  <li key={line}>{line}</li>
                ))}
              </ol>
              {preset.helpUrl && preset.helpLinkText ? (
                <div className="mt-3">
                  <Button
                    variant="outline"
                    size="xs"
                    onClick={() => window.open(preset.helpUrl, "_blank", "noopener,noreferrer")}
                  >
                    {preset.helpLinkText}
                  </Button>
                </div>
              ) : null}
              <div className="mt-5 grid max-w-md gap-3">
                <Text
                  label="Email address"
                  autoComplete="email"
                  value={imap.email}
                  onChange={(nextEmail) =>
                    setImap({
                      ...imap,
                      email: nextEmail,
                      username: nextEmail,
                      imapUsername: defaultImapUsername(provider, nextEmail),
                      smtpUsername: nextEmail,
                      name: nextEmail,
                    })
                  }
                />
                <Text
                  label="App-specific password"
                  type="password"
                  autoComplete="current-password"
                  value={imap.password}
                  onChange={(password) => setImap({ ...imap, password })}
                />
              </div>
              <details className="mt-4 max-w-md rounded-md border border-border px-3 py-2 text-xs">
                <summary className="cursor-pointer text-muted-foreground">
                  Server settings (already filled in for {preset.label})
                </summary>
                <div className="mt-3 grid gap-3 sm:grid-cols-2">
                  <Text
                    label="IMAP host"
                    value={imap.imapHost}
                    onChange={(imapHost) => setImap({ ...imap, imapHost })}
                  />
                  <NumberField
                    label="IMAP port"
                    value={imap.imapPort}
                    onChange={(imapPort) => setImap({ ...imap, imapPort })}
                  />
                  <Text
                    label="IMAP username"
                    autoComplete="username"
                    value={imap.imapUsername}
                    onChange={(imapUsername) => setImap({ ...imap, imapUsername })}
                  />
                  <Text
                    label="SMTP host"
                    value={imap.smtpHost}
                    onChange={(smtpHost) => setImap({ ...imap, smtpHost })}
                  />
                  <NumberField
                    label="SMTP port"
                    value={imap.smtpPort}
                    onChange={(smtpPort) => setImap({ ...imap, smtpPort })}
                  />
                  <Text
                    label="SMTP username"
                    autoComplete="username"
                    value={imap.smtpUsername}
                    onChange={(smtpUsername) => setImap({ ...imap, smtpUsername })}
                  />
                  <NumberField
                    label="IMAP max connections"
                    value={imap.imapMaxConnections}
                    onChange={(imapMaxConnections) => setImap({ ...imap, imapMaxConnections })}
                  />
                </div>
              </details>
            </>
          ) : (
            <>
              <div className="grid gap-3 sm:grid-cols-2">
                <Text
                  label="Account name"
                  value={imap.name}
                  onChange={(name) => setImap({ ...imap, name })}
                />
                <Text
                  label="Email"
                  autoComplete="email"
                  value={imap.email}
                  onChange={(nextEmail) => setImap({ ...imap, email: nextEmail })}
                />
              </div>
              <fieldset className="mt-4 grid min-w-0 gap-3 sm:grid-cols-2">
                <legend className="col-span-full mb-1 text-xs font-medium">
                  Incoming mail (IMAP)
                </legend>
                <Text
                  label="IMAP host"
                  hint="Usually imap.yourprovider.com"
                  value={imap.imapHost}
                  onChange={(imapHost) => setImap({ ...imap, imapHost })}
                />
                <NumberField
                  label="IMAP port"
                  hint="Usually 993"
                  value={imap.imapPort}
                  onChange={(imapPort) => setImap({ ...imap, imapPort })}
                />
              </fieldset>
              <fieldset className="mt-4 grid min-w-0 gap-3 sm:grid-cols-2">
                <legend className="col-span-full mb-1 text-xs font-medium">
                  Outgoing mail (SMTP)
                </legend>
                <Text
                  label="SMTP host"
                  hint="Usually smtp.yourprovider.com"
                  value={imap.smtpHost}
                  onChange={(smtpHost) => setImap({ ...imap, smtpHost })}
                />
                <NumberField
                  label="SMTP port"
                  hint="Usually 587"
                  value={imap.smtpPort}
                  onChange={(smtpPort) => setImap({ ...imap, smtpPort })}
                />
              </fieldset>
              <fieldset className="mt-4 grid min-w-0 gap-3 sm:grid-cols-2">
                <legend className="col-span-full mb-1 text-xs font-medium">Sign in</legend>
                <Text
                  label="Username"
                  autoComplete="username"
                  value={imap.username}
                  onChange={(username) =>
                    setImap({
                      ...imap,
                      username,
                      imapUsername: username,
                      smtpUsername: username,
                    })
                  }
                />
                <Text
                  label="Password"
                  type="password"
                  autoComplete="current-password"
                  value={imap.password}
                  onChange={(password) => setImap({ ...imap, password })}
                />
              </fieldset>
              <details className="mt-4 max-w-md rounded-md border border-border px-3 py-2 text-xs">
                <summary className="cursor-pointer text-muted-foreground">
                  Advanced settings
                </summary>
                <div className="mt-3 grid gap-3 sm:grid-cols-2">
                  <Text
                    label="IMAP username (if different)"
                    value={imap.imapUsername}
                    onChange={(imapUsername) => setImap({ ...imap, imapUsername })}
                  />
                  <Text
                    label="SMTP username (if different)"
                    value={imap.smtpUsername}
                    onChange={(smtpUsername) => setImap({ ...imap, smtpUsername })}
                  />
                  <Text
                    label="SMTP password (if different)"
                    type="password"
                    value={imap.smtpPassword}
                    onChange={(smtpPassword) => setImap({ ...imap, smtpPassword })}
                  />
                  <NumberField
                    label="IMAP max connections"
                    value={imap.imapMaxConnections}
                    onChange={(imapMaxConnections) => setImap({ ...imap, imapMaxConnections })}
                  />
                </div>
              </details>
            </>
          )}
          <div className="mt-4 flex gap-2">
            <Button
              size="sm"
              disabled={
                saveImap.isPending ||
                !imap.email ||
                !imap.imapHost ||
                !imap.smtpHost ||
                !imap.password ||
                imap.imapMaxConnections < 1
              }
              onClick={() => saveImap.mutate()}
            >
              {saveImap.isPending ? "Connecting…" : "Test and save"}
            </Button>
            <Button
              variant="ghost"
              size="sm"
              disabled={saveImap.isPending}
              onClick={() => setStep(2)}
            >
              Back
            </Button>
          </div>
        </section>
      ) : null}
      {step === 4 ? (
        <FirstSync
          onOpenNow={() => navigate({ to: "/now" })}
          onManage={() => navigate({ to: "/accounts" })}
          sync={sync}
        />
      ) : null}
    </Page>
  );
}

const STEP_TITLES = {
  1: "Set up your email",
  2: "Choose a provider",
  3: "Sign in",
  4: "First sync",
} as const;

const STEP_LABELS = ["Welcome", "Provider", "Sign in", "First sync"];

function StepIndicator({ step }: { step: 1 | 2 | 3 | 4 }) {
  return (
    <ol aria-label="Setup steps" className="flex flex-wrap gap-x-5 gap-y-1 pb-2.5 pt-1">
      {STEP_LABELS.map((label, index) => {
        const number = index + 1;
        const done = number < step;
        const current = number === step;
        return (
          <li
            key={label}
            aria-current={current ? "step" : undefined}
            className={cn(
              "flex items-center gap-1.5 font-mono text-2xs",
              current ? "text-foreground" : done ? "text-primary" : "text-muted-foreground",
            )}
          >
            {done ? <Check className="size-3" /> : <span>{String(number).padStart(2, "0")}</span>}
            {label}
          </li>
        );
      })}
    </ol>
  );
}

function FirstSync({
  sync,
  onOpenNow,
  onManage,
}: {
  sync: { current: number; total: number } | undefined;
  onOpenNow: () => void;
  onManage: () => void;
}) {
  const [started, setStarted] = useState(false);
  useEffect(() => {
    if (sync) setStarted(true);
  }, [sync]);
  const phase = sync ? "running" : started ? "done" : "waiting";
  const percent =
    phase === "done" ? 100 : sync ? Math.round((sync.current / Math.max(1, sync.total)) * 100) : 0;
  return (
    <section>
      <p className="text-sm text-muted-foreground">mxr keeps syncing after you leave this page.</p>
      <div className="mt-5 border-y border-border py-5" role="status">
        <div className="text-md font-semibold">
          {phase === "running" && sync
            ? `Syncing: ${sync.current.toLocaleString()} of ${plural(sync.total, "message")}`
            : phase === "done"
              ? "First sync finished"
              : "Waiting for the first sync to start…"}
        </div>
        <div
          className="mt-3 h-1.5 overflow-hidden bg-muted"
          role="progressbar"
          aria-label="First sync progress"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={phase === "waiting" ? undefined : percent}
        >
          <div
            className={cn("h-full bg-primary", phase === "waiting" && "w-1/4 animate-pulse")}
            style={phase === "waiting" ? undefined : { width: `${percent}%` }}
          />
        </div>
      </div>
      <div className="mt-4 flex gap-2">
        <Button size="sm" onClick={onOpenNow}>
          Open Now
        </Button>
        <Button variant="ghost" size="sm" onClick={onManage}>
          Manage accounts
        </Button>
      </div>
    </section>
  );
}

const providerTiles = [
  { id: "gmail" as const, label: "Gmail", description: "Google personal or Workspace", Icon: Mail },
  {
    id: "outlook_work" as const,
    label: "Microsoft 365",
    description: "Work or school email",
    Icon: Building2,
  },
  {
    id: "outlook_personal" as const,
    label: "Outlook.com",
    description: "Outlook, Hotmail, or Live",
    Icon: Mail,
  },
  {
    id: "icloud" as const,
    label: "iCloud Mail",
    description: "Apple iCloud email",
    Icon: Cloud,
  },
  {
    id: "fastmail" as const,
    label: "Fastmail",
    description: "Fastmail account",
    Icon: Mail,
  },
  {
    id: "imap" as const,
    label: "Other email",
    description: "Custom IMAP and SMTP",
    Icon: Server,
  },
];

function Text({
  label,
  value,
  onChange,
  type = "text",
  autoComplete,
  hint,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  type?: string;
  autoComplete?: string;
  hint?: string;
}) {
  const id = useId();
  const hintId = `${id}-hint`;
  return (
    <div className="space-y-1">
      <Label htmlFor={id}>{label}</Label>
      <Input
        id={id}
        type={type}
        value={value}
        autoComplete={autoComplete}
        aria-describedby={hint ? hintId : undefined}
        onChange={(event) => onChange(event.target.value)}
      />
      {hint ? (
        <p id={hintId} className="text-2xs text-muted-foreground">
          {hint}
        </p>
      ) : null}
    </div>
  );
}

function NumberField({
  label,
  value,
  onChange,
  hint,
}: {
  label: string;
  value: number;
  onChange: (value: number) => void;
  hint?: string;
}) {
  const id = useId();
  const hintId = `${id}-hint`;
  return (
    <div className="space-y-1">
      <Label htmlFor={id}>{label}</Label>
      <Input
        id={id}
        type="number"
        inputMode="numeric"
        value={value}
        aria-describedby={hint ? hintId : undefined}
        onChange={(event) => onChange(Number(event.target.value))}
      />
      {hint ? (
        <p id={hintId} className="text-2xs text-muted-foreground">
          {hint}
        </p>
      ) : null}
    </div>
  );
}
