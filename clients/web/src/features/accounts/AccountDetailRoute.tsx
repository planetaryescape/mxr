import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate, useParams } from "@tanstack/react-router";
import { CheckCircle2, KeyRound, Trash2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";

import {
  addAccountAddress,
  completeAuthSession,
  fetchAccountAddresses,
  fetchAccounts,
  fetchAuthSession,
  removeAccount,
  removeAccountAddress,
  repairAccount,
  setDefaultAccount,
  setPrimaryAccountAddress,
  startAuthSession,
  disableAccount,
  testAccount,
  type AccountConfig,
} from "./api";
import { describeAuthSession, isTerminalAuthState } from "./authSession";
import { mailService } from "./mailService";
import { claimAccountReauthRequest } from "./reauthRequest";
import { OnboardingRoute } from "@/features/onboarding/OnboardingRoute";
import type { RuntimeAccount } from "@/features/compose/api";
import { Details } from "@/components/Details";
import { Page, PageSection } from "@/components/Page";
import {
  FactList,
  PageEmpty,
  PageError,
  PageSkeleton,
  RuledList,
  RuledRow,
} from "@/components/PageParts";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
} from "@/components/ui/alert-dialog";
import {
  clearAllUnsavedDraftCopies,
  clearUnsavedDraftCopiesForAccount,
} from "@/features/compose/session/unsavedDraftText";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { AccountSyncDetails } from "@/features/freshness/AccountSyncHealth";
import { useHeldPending } from "@/hooks/useDelayedPending";

const PARENT = { to: "/accounts", label: "Accounts" };

export function AccountDetailRoute() {
  const { key } = useParams({ from: "/accounts/$key" });
  if (key === "new") return <OnboardingRoute />;
  return <AccountDetail keyParam={key} />;
}

function AccountDetail({ keyParam }: { keyParam: string }) {
  const navigate = useNavigate();
  const qc = useQueryClient();
  const accounts = useQuery({ queryKey: ["accounts"], queryFn: fetchAccounts });
  const accountsHeld = useHeldPending(accounts.isPending);
  const account = accounts.data?.accounts.find(
    (item) => item.key === keyParam || item.account_id === keyParam,
  );
  const addresses = useQuery({
    queryKey: ["account-addresses", account?.account_id],
    queryFn: () => fetchAccountAddresses(account?.account_id ?? ""),
    enabled: Boolean(account?.account_id),
  });
  const addressesHeld = useHeldPending(addresses.isPending);
  const [alias, setAlias] = useState("");
  const [purgeLocalData, setPurgeLocalData] = useState(false);
  const [authSessionId, setAuthSessionId] = useState<string | null>(null);
  const autoReauthStarted = useRef(false);
  const authSession = useQuery({
    queryKey: ["auth-session", authSessionId],
    queryFn: () => fetchAuthSession(authSessionId ?? ""),
    enabled: Boolean(authSessionId),
    refetchInterval: (query) => {
      const state = query.state.data?.session.state;
      return state && isTerminalAuthState(state) ? false : 1500;
    },
  });
  const test = useMutation({
    mutationFn: () => testAccount(accountConfig(account)),
    onSuccess: (result) => toast.success(result.result.summary || "The connection works"),
    onError: (error) => toast.error("Connection check failed", { description: error.message }),
  });
  const repair = useMutation({
    mutationFn: () => repairAccount(accountConfig(account)),
    onSuccess: () => {
      toast.success("Password saved again");
      void qc.invalidateQueries({ queryKey: ["accounts"] });
    },
    onError: (error) => toast.error("Couldn't save the password", { description: error.message }),
  });
  const addAlias = useMutation({
    mutationFn: () => addAccountAddress(account?.account_id ?? "", alias),
    onSuccess: () => {
      setAlias("");
      void qc.invalidateQueries({ queryKey: ["account-addresses", account?.account_id] });
    },
    onError: (error) => toast.error("Could not add the address", { description: error.message }),
  });
  const removeAlias = useMutation({
    mutationFn: (email: string) => removeAccountAddress(account?.account_id ?? "", email),
    onSuccess: () =>
      void qc.invalidateQueries({ queryKey: ["account-addresses", account?.account_id] }),
    onError: (error) => toast.error("Could not remove the address", { description: error.message }),
  });
  const setPrimaryAlias = useMutation({
    mutationFn: (email: string) => setPrimaryAccountAddress(account?.account_id ?? "", email),
    onSuccess: () => {
      toast.success("Main address changed");
      void qc.invalidateQueries({ queryKey: ["account-addresses", account?.account_id] });
    },
    onError: (error) =>
      toast.error("Couldn't change the main address", { description: error.message }),
  });
  const makeDefault = useMutation({
    mutationFn: () => setDefaultAccount(account?.key ?? keyParam),
    onSuccess: () => {
      toast.success("Default account updated");
      void qc.invalidateQueries({ queryKey: ["accounts"] });
    },
    onError: (error) => toast.error("Could not change the default", { description: error.message }),
  });
  const disable = useMutation({
    mutationFn: () => disableAccount(account?.key ?? keyParam),
    onSuccess: () => {
      toast.success("Account paused");
      void qc.invalidateQueries({ queryKey: ["accounts"] });
    },
    onError: (error) => toast.error("Couldn't pause the account", { description: error.message }),
  });
  const reauth = useMutation({
    mutationFn: () => startAuthSession(accountConfig(account), true),
    onSuccess: (result) => {
      setAuthSessionId(result.session.session_id);
      if (result.session.verification_uri || result.session.auth_url) {
        window.open(
          result.session.verification_uri ?? result.session.auth_url ?? undefined,
          "_blank",
          "noopener,noreferrer",
        );
      }
      toast.success("Sign-in started");
    },
    onError: (error) => toast.error("Couldn't start the sign-in", { description: error.message }),
  });
  const completeReauth = useMutation({
    mutationFn: () => completeAuthSession(authSessionId ?? ""),
    onSuccess: () => {
      toast.success("Signed in");
      setAuthSessionId(null);
      void qc.invalidateQueries({ queryKey: ["accounts"] });
    },
    onError: (error) => toast.error("Couldn't finish the sign-in", { description: error.message }),
  });
  const remove = useMutation({
    mutationFn: () => removeAccount(keyParam, purgeLocalData),
    onSuccess: async () => {
      if (purgeLocalData) clearAllUnsavedDraftCopies();
      else clearUnsavedDraftCopiesForAccount(account?.account_id ?? keyParam);
      toast.success("Account removed");
      void qc.invalidateQueries({ queryKey: ["accounts"] });
      await navigate({ to: "/accounts" });
    },
    onError: (error) => toast.error("Could not remove the account", { description: error.message }),
  });

  useEffect(() => {
    autoReauthStarted.current = false;
  }, [keyParam]);

  useEffect(() => {
    if (!account || authSessionId || autoReauthStarted.current || !isOauthAccount(account)) return;
    if (!claimAccountReauthRequest(account)) return;
    autoReauthStarted.current = true;
    reauth.mutate();
  }, [account, authSessionId, reauth]);

  if (accounts.isPending || accountsHeld)
    return (
      <Page title="Account" parent={PARENT}>
        <PageSkeleton rows={4} label="Loading account" />
      </Page>
    );
  if (accounts.isError)
    return (
      <Page title="Account" parent={PARENT}>
        <PageError
          title="Couldn't load this account"
          error={accounts.error}
          onRetry={() => void accounts.refetch()}
        />
      </Page>
    );
  if (!account)
    return (
      <Page title="Account not found" parent={PARENT}>
        <PageEmpty
          title={`No account called "${keyParam}"`}
          body="It may have been removed on another device."
          action={
            <Button size="sm" variant="outline" onClick={() => void navigate({ to: "/accounts" })}>
              All accounts
            </Button>
          }
        />
      </Page>
    );

  const session = authSession.data?.session;
  const authStatus = describeAuthSession(session, providerName(account));
  const signInUrl = session?.verification_uri ?? session?.auth_url;
  const capabilities = Object.entries(account.capabilities ?? {});

  return (
    <Page
      parent={PARENT}
      title={account.name || account.email}
      description={[
        account.email,
        mailService(account),
        account.is_default ? "sends by default" : null,
        account.enabled ? null : "paused",
      ]
        .filter(Boolean)
        .join(" · ")}
      overflow={[
        {
          label: test.isPending ? "Checking…" : "Check the connection",
          onSelect: () => test.mutate(),
          disabled: test.isPending,
        },
        ...(isOauthAccount(account)
          ? [
              {
                label: "Sign in again",
                icon: KeyRound,
                onSelect: () => reauth.mutate(),
                disabled:
                  reauth.isPending ||
                  Boolean(authSessionId && (!session || !isTerminalAuthState(session.state))),
              },
            ]
          : []),
        ...(account.is_default
          ? []
          : [
              {
                label: "Send from this by default",
                icon: CheckCircle2,
                onSelect: () => makeDefault.mutate(),
                disabled: makeDefault.isPending,
              },
            ]),
      ]}
    >
      <div className="max-w-[44rem]">
        {session ? (
          <PageSection title="Sign in">
            {session.user_code ? (
              <div className="mb-2 font-mono text-2xl tracking-widest text-primary">
                {session.user_code}
              </div>
            ) : null}
            <p
              role="status"
              className={
                authStatus.tone === "error"
                  ? "type-body text-destructive"
                  : authStatus.tone === "ready"
                    ? "type-body text-success"
                    : "type-body text-text-2"
              }
            >
              {authStatus.text}
            </p>
            <div className="mt-3 flex flex-wrap items-center gap-2">
              {signInUrl && !isTerminalAuthState(session.state) ? (
                <>
                  <Button
                    variant="outline"
                    size="sm"
                    onClick={() => window.open(signInUrl, "_blank", "noopener,noreferrer")}
                  >
                    Open sign-in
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
                </>
              ) : null}
              <Button
                size="sm"
                disabled={session.state !== "authorized" || completeReauth.isPending}
                onClick={() => completeReauth.mutate()}
              >
                Finish sign-in
              </Button>
              {isTerminalAuthState(session.state) && session.state !== "authorized" ? (
                <Button
                  variant="outline"
                  size="sm"
                  disabled={reauth.isPending}
                  onClick={() => {
                    setAuthSessionId(null);
                    reauth.mutate();
                  }}
                >
                  Try sign-in again
                </Button>
              ) : null}
              <Button variant="ghost" size="sm" onClick={() => setAuthSessionId(null)}>
                Cancel
              </Button>
            </div>
          </PageSection>
        ) : null}

        <PageSection title="New mail">
          <AccountSyncDetails
            accountId={account.account_id}
            onSignIn={isOauthAccount(account) ? () => reauth.mutate() : undefined}
          />
        </PageSection>

        <PageSection
          title="Your other addresses"
          description="Other addresses that belong to you. You can send from them."
        >
          <form
            className="mb-3 flex max-w-md gap-2"
            onSubmit={(event) => {
              event.preventDefault();
              if (alias.trim()) addAlias.mutate();
            }}
          >
            <Input
              aria-label="New address"
              value={alias}
              onChange={(event) => setAlias(event.target.value)}
              placeholder="alias@example.com"
              type="email"
              autoCapitalize="none"
              className="h-8 text-sm"
            />
            <Button
              type="submit"
              size="sm"
              variant="outline"
              disabled={!alias.trim() || addAlias.isPending}
            >
              Add
            </Button>
          </form>
          {addresses.isPending || addressesHeld ? (
            <PageSkeleton rows={2} label="Loading addresses" />
          ) : addresses.isError ? (
            <PageError
              title="Couldn't load your addresses"
              error={addresses.error}
              onRetry={() => void addresses.refetch()}
            />
          ) : (addresses.data?.addresses ?? []).length === 0 ? (
            <p className="type-body text-text-2">
              Only {account.email} for now. Addresses you add appear here.
            </p>
          ) : (
            <RuledList label="Your other addresses">
              {(addresses.data?.addresses ?? []).map((address) => (
                <RuledRow
                  key={address.email}
                  title={address.email}
                  meta={address.is_primary ? "Main address" : undefined}
                  actions={
                    address.is_primary ? undefined : (
                      <>
                        <Button
                          variant="ghost"
                          size="sm"
                          disabled={setPrimaryAlias.isPending}
                          onClick={() => setPrimaryAlias.mutate(address.email)}
                        >
                          Make main
                        </Button>
                        <AlertDialog>
                          <AlertDialogTrigger asChild>
                            <Button variant="ghost" size="sm" disabled={removeAlias.isPending}>
                              Remove
                            </Button>
                          </AlertDialogTrigger>
                          <AlertDialogContent>
                            <AlertDialogHeader>
                              <AlertDialogTitle>Remove {address.email}?</AlertDialogTitle>
                              <AlertDialogDescription>
                                You can't send from this address until you add it again.
                              </AlertDialogDescription>
                            </AlertDialogHeader>
                            <AlertDialogFooter>
                              <AlertDialogCancel autoFocus>Cancel</AlertDialogCancel>
                              <AlertDialogAction
                                variant="destructive"
                                onClick={() => removeAlias.mutate(address.email)}
                              >
                                Remove
                              </AlertDialogAction>
                            </AlertDialogFooter>
                          </AlertDialogContent>
                        </AlertDialog>
                      </>
                    )
                  }
                />
              ))}
            </RuledList>
          )}
        </PageSection>

        <PageSection title="Pause or remove">
          <div className="flex flex-wrap items-center gap-2">
            {account.enabled ? (
              <AlertDialog>
                <AlertDialogTrigger asChild>
                  <Button variant="outline" size="sm" disabled={disable.isPending}>
                    Pause this account
                  </Button>
                </AlertDialogTrigger>
                <AlertDialogContent>
                  <AlertDialogHeader>
                    <AlertDialogTitle>Pause {account.email}?</AlertDialogTitle>
                    <AlertDialogDescription>
                      mxr stops checking and sending mail for this account. Mail already on this
                      computer stays.
                    </AlertDialogDescription>
                  </AlertDialogHeader>
                  <AlertDialogFooter>
                    <AlertDialogCancel>Cancel</AlertDialogCancel>
                    <AlertDialogAction variant="destructive" onClick={() => disable.mutate()}>
                      Pause
                    </AlertDialogAction>
                  </AlertDialogFooter>
                </AlertDialogContent>
              </AlertDialog>
            ) : null}
            <AlertDialog>
              <AlertDialogTrigger asChild>
                <Button
                  variant="outline"
                  size="sm"
                  className="text-danger hover:text-danger"
                  disabled={remove.isPending}
                >
                  <Trash2 className="size-3" />
                  Remove account
                </Button>
              </AlertDialogTrigger>
              <AlertDialogContent>
                <AlertDialogHeader>
                  <AlertDialogTitle>Remove {account.name || account.email}?</AlertDialogTitle>
                  <AlertDialogDescription>
                    mxr forgets this account. Your mail service keeps its copy. Choose if the copy
                    on this computer goes too.
                  </AlertDialogDescription>
                </AlertDialogHeader>
                <div className="flex items-center gap-2">
                  <Checkbox
                    id="purge-local-data"
                    checked={purgeLocalData}
                    onCheckedChange={(checked) => setPurgeLocalData(checked === true)}
                  />
                  <Label htmlFor="purge-local-data" className="type-body font-normal">
                    Also delete the mail on this computer
                  </Label>
                </div>
                <AlertDialogFooter>
                  <AlertDialogCancel disabled={remove.isPending}>Cancel</AlertDialogCancel>
                  <AlertDialogAction
                    variant="destructive"
                    disabled={remove.isPending}
                    onClick={() => remove.mutate()}
                  >
                    {purgeLocalData ? "Remove and delete the copy" : "Remove"}
                  </AlertDialogAction>
                </AlertDialogFooter>
              </AlertDialogContent>
            </AlertDialog>
          </div>
        </PageSection>

        <Details>
          <FactList
            facts={[
              ["Provider", account.provider_kind],
              ["Receives with", account.sync_kind ?? account.provider_kind],
              [
                "Sends with",
                account.send_kind ?? (account.capabilities?.supports_send ? "yes" : "no"),
              ],
              ...capabilities.map(([name, value]): [string, string] => [
                sentence(name),
                value ? "yes" : "no",
              ]),
            ]}
          />
          {isOauthAccount(account) ? null : (
            <div className="mt-4">
              <Button
                variant="outline"
                size="sm"
                onClick={() => repair.mutate()}
                disabled={repair.isPending}
              >
                Save the password again
              </Button>
              <p className="type-meta mt-1.5 text-text-2">
                Writes this account's password to the secrets file on the computer that runs mxr.
              </p>
            </div>
          )}
        </Details>
      </div>
    </Page>
  );
}

function sentence(name: string): string {
  const words = name.replace(/_/g, " ");
  return words.charAt(0).toUpperCase() + words.slice(1);
}

function providerName(account: RuntimeAccount): string {
  const kind = account.sync_kind ?? account.provider_kind;
  if (kind.includes("gmail")) return "Google";
  if (kind.includes("outlook")) return "Microsoft";
  return "your mail service";
}

function isOauthAccount(account: RuntimeAccount): boolean {
  const syncKind = account.sync_kind ?? account.provider_kind;
  return syncKind.includes("gmail") || syncKind.includes("outlook");
}

function accountConfig(account: RuntimeAccount | undefined): AccountConfig {
  if (!account) throw new Error("Account not loaded");
  return {
    key: account.key ?? account.account_id,
    name: account.name,
    email: account.email,
    enabled: account.enabled,
    is_default: false,
    sync: account.sync,
    send: account.send,
  };
}
