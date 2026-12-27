import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { Check } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";

import { Page } from "@/components/Page";
import { Button } from "@/components/ui/button";
import {
  discoverAccountSettings,
  type AccountDiscovery,
  type ImapAccountInput,
} from "@/features/accounts/api";
import { SetupApps } from "@/features/apps/AppList";
import { plural } from "@/lib/format";
import { cn } from "@/lib/utils";
import { useConnectionStore } from "@/state/connectionStore";

import { Text } from "./fields";
import { MailServerSignIn } from "./MailServerSignIn";
import { OauthSignIn } from "./OauthSignIn";
import { ProviderPicker } from "./ProviderPicker";
import { imapDraft, isOauthProvider, type Provider } from "./providers";

const NO_ADDRESS = "Enter your email address.";
const NOT_AN_ADDRESS = "Enter a full email address, such as you@example.com.";

export function OnboardingRoute() {
  const navigate = useNavigate();
  const qc = useQueryClient();
  const sync = useConnectionStore((state) => state.syncProgress);
  const [step, setStep] = useState<1 | 2 | 3 | 4>(1);
  const [provider, setProvider] = useState<Provider>("gmail");
  const [email, setEmail] = useState("");
  const [emailProblem, setEmailProblem] = useState<string | null>(null);
  const [servers, setServers] = useState<ImapAccountInput>(() => imapDraft("imap", ""));
  const [notFound, setNotFound] = useState(false);
  const content = useRef<HTMLDivElement>(null);
  const shownStep = useRef(step);

  useEffect(() => {
    if (shownStep.current === step) return;
    shownStep.current = step;
    content.current?.focus();
  }, [step]);

  const discover = useMutation({
    mutationFn: discoverAccountSettings,
    onSuccess: ({ discovery }, address) => {
      if (discovery.provider === "unknown") {
        chooseByHand(true);
        return;
      }
      signIn(discovery.provider, address, discovery);
    },
    onError: () => chooseByHand(true),
  });

  function chooseByHand(lookupFailed: boolean) {
    setNotFound(lookupFailed);
    if (lookupFailed) setProvider("imap");
    setStep(2);
  }

  function signIn(next: Provider, address: string, found?: AccountDiscovery) {
    setProvider(next);
    setServers(imapDraft(next, address, found));
    setStep(3);
  }

  function connected() {
    toast.success("Account connected");
    void qc.invalidateQueries({ queryKey: ["accounts"] });
    setStep(4);
  }

  const signInNavigation = {
    onConnected: connected,
    onBack: () => setStep(1),
    onChooseProvider: () => chooseByHand(false),
  };

  return (
    <Page
      eyebrow="Add an account"
      title={STEP_TITLES[step]}
      width="narrow"
      tabs={<StepIndicator step={step} />}
    >
      <div ref={content} tabIndex={-1} className="outline-none">
        {step === 1 ? (
          <form
            noValidate
            onSubmit={(event) => {
              event.preventDefault();
              const address = email.trim();
              const field = event.currentTarget.elements.namedItem("email");
              if (field instanceof HTMLInputElement && !field.checkValidity()) {
                setEmailProblem(address ? NOT_AN_ADDRESS : NO_ADDRESS);
                field.focus();
                return;
              }
              setEmail(address);
              discover.mutate(address);
            }}
          >
            <p className="max-w-[60ch] text-sm leading-relaxed text-muted-foreground">
              mxr keeps a private copy of your email on this computer so search is instant and your
              messages stay readable offline. Enter your address and mxr finds the settings.
            </p>
            <div className="mt-5 max-w-sm">
              <Text
                label="Email address"
                type="email"
                name="email"
                autoComplete="email"
                enterKeyHint="next"
                required
                placeholder="you@example.com"
                value={email}
                problem={emailProblem}
                onChange={(value) => {
                  setEmail(value);
                  setEmailProblem(null);
                }}
              />
            </div>
            <Button type="submit" className="mt-4" size="sm" disabled={discover.isPending}>
              {discover.isPending ? "Finding your settings…" : "Continue"}
            </Button>
          </form>
        ) : null}
        {step === 2 ? (
          <form
            onSubmit={(event) => {
              event.preventDefault();
              signIn(provider, email);
            }}
          >
            {notFound ? (
              <p className="mb-4 max-w-[60ch] text-sm text-muted-foreground">
                mxr could not find the settings for {email}. Choose your provider, or choose Other
                email to enter the servers yourself.
              </p>
            ) : null}
            <ProviderPicker provider={provider} onChange={setProvider} />
            <div className="mt-4 flex gap-2">
              <Button type="submit" size="sm">
                Continue
              </Button>
              <Button variant="ghost" size="sm" onClick={() => setStep(1)}>
                Back
              </Button>
            </div>
          </form>
        ) : null}
        {step === 3 && isOauthProvider(provider) ? (
          <OauthSignIn provider={provider} email={email} {...signInNavigation} />
        ) : null}
        {step === 3 && !isOauthProvider(provider) ? (
          <MailServerSignIn provider={provider} initial={servers} {...signInNavigation} />
        ) : null}
        {step === 4 ? (
          <FirstSync
            onOpenNow={() => navigate({ to: "/now" })}
            onManage={() => navigate({ to: "/accounts" })}
            sync={sync}
          />
        ) : null}
      </div>
    </Page>
  );
}

const STEP_TITLES = {
  1: "Set up your email",
  2: "Choose a provider",
  3: "Sign in",
  4: "First sync",
} as const;

const STEP_LABELS = ["Email", "Provider", "Sign in", "First sync"];

function StepIndicator({ step }: { step: 1 | 2 | 3 | 4 }) {
  return (
    <ol aria-label="Setup steps" className="flex gap-x-3 whitespace-nowrap pb-2.5 pt-1 sm:gap-x-5">
      {STEP_LABELS.map((label, index) => {
        const number = index + 1;
        const done = number < step;
        const current = number === step;
        return (
          <li
            key={label}
            aria-current={current ? "step" : undefined}
            className={cn(
              "type-meta flex items-center gap-1.5 tabular-nums",
              current ? "text-foreground" : done ? "text-primary" : "text-muted-foreground",
            )}
          >
            {done ? <Check className="size-3" /> : <span>{number}</span>}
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
      <SetupApps />
    </section>
  );
}
