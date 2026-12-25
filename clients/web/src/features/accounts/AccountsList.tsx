import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { MoreHorizontal, Plus } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";

import { disableAccount, fetchAccounts, setDefaultAccount } from "./api";
import { AccountIdentityDialog } from "./AccountIdentityDialog";
import { mailService } from "./mailService";
import { useAccountIdentities } from "./useAccountIdentities";
import { PageEmpty, PageError, PageSkeleton } from "@/components/PageParts";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import type { RuntimeAccount } from "@/features/compose/api";
import { AccountMark } from "@/components/AccountMark";
import { SyncHealthWords } from "@/features/freshness/AccountSyncHealth";
import { useHeldPending } from "@/hooks/useDelayedPending";

export function AddAccountButton({ variant = "default" }: { variant?: "default" | "outline" }) {
  return (
    <Button size="sm" variant={variant} asChild>
      <Link to="/accounts/$key" params={{ key: "new" }}>
        <Plus className="size-3.5" />
        Add account
      </Link>
    </Button>
  );
}

export function AccountsList() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const [confirmDisable, setConfirmDisable] = useState<RuntimeAccount | null>(null);
  const [editingIdentity, setEditingIdentity] = useState<RuntimeAccount | null>(null);
  const identities = useAccountIdentities();
  const accounts = useQuery({ queryKey: ["accounts"], queryFn: fetchAccounts });
  const accountsHeld = useHeldPending(accounts.isPending);
  const makeDefault = useMutation({
    mutationFn: setDefaultAccount,
    onSuccess: () => {
      toast.success("Default account updated");
      void qc.invalidateQueries({ queryKey: ["accounts"] });
    },
    onError: (error) =>
      toast.error("Couldn't change the default account", { description: error.message }),
  });
  const disable = useMutation({
    mutationFn: disableAccount,
    onSuccess: () => {
      toast.success("Account paused");
      setConfirmDisable(null);
      void qc.invalidateQueries({ queryKey: ["accounts"] });
    },
    onError: (error) => toast.error("Couldn't pause the account", { description: error.message }),
  });
  const rows = accounts.data?.accounts ?? [];

  if (accounts.isPending || accountsHeld) return <PageSkeleton rows={3} label="Loading accounts" />;
  if (accounts.isError)
    return (
      <PageError
        title="Couldn't load your accounts"
        error={accounts.error}
        onRetry={() => void accounts.refetch()}
      />
    );
  if (rows.length === 0)
    return (
      <div className="py-4">
        <PageEmpty
          title="No accounts yet"
          body="Your mailboxes appear here. Connect Gmail, Outlook or any other mailbox to start."
        />
      </div>
    );

  return (
    <>
      <ul aria-label="Accounts" className="divide-y divide-rule-soft">
        {rows.map((account) => {
          const key = account.key ?? account.account_id;
          const mark = identities.byId.get(account.account_id);
          const name = account.name || account.email;
          const state = account.enabled ? (
            <SyncHealthWords accountId={account.account_id} />
          ) : (
            <span className="type-meta text-text-2">Paused</span>
          );
          return (
            <li key={account.account_id} className="flex items-center gap-3 py-3">
              {mark ? <AccountMark identity={mark} size="header" /> : null}
              <button
                type="button"
                onClick={() => void navigate({ to: "/accounts/$key", params: { key } })}
                aria-label={`${name} (${account.email})`}
                className="min-w-0 flex-1 rounded-sm text-left outline-none focus-visible:ring-2 focus-visible:ring-ring"
              >
                <span className="type-body block truncate font-medium text-text-1">{name}</span>
                <span className="type-meta block break-words text-text-2">
                  {account.email} · {mailService(account)}
                  {account.capabilities?.supports_send ? "" : " · can't send"}
                  {account.is_default ? " · sends by default" : ""}
                </span>
                <span className="block sm:hidden">{state}</span>
              </button>
              <span className="hidden sm:block">{state}</span>
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    aria-label={`More for ${name}`}
                    className="text-text-2"
                  >
                    <MoreHorizontal className="size-4" />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  <DropdownMenuItem
                    onSelect={() => void navigate({ to: "/accounts/$key", params: { key } })}
                  >
                    Open
                  </DropdownMenuItem>
                  {account.key && mark ? (
                    <DropdownMenuItem onSelect={() => setEditingIdentity(account)}>
                      Colour and tag
                    </DropdownMenuItem>
                  ) : null}
                  {account.is_default ? null : (
                    <DropdownMenuItem
                      disabled={!account.key || makeDefault.isPending}
                      onSelect={() => account.key && makeDefault.mutate(account.key)}
                    >
                      Send from this by default
                    </DropdownMenuItem>
                  )}
                  {account.enabled ? (
                    <DropdownMenuItem
                      disabled={!account.key || disable.isPending}
                      onSelect={() => setConfirmDisable(account)}
                    >
                      Pause this account
                    </DropdownMenuItem>
                  ) : null}
                </DropdownMenuContent>
              </DropdownMenu>
            </li>
          );
        })}
      </ul>
      <AccountIdentityDialog
        account={editingIdentity}
        identities={identities}
        onClose={() => setEditingIdentity(null)}
      />
      <AlertDialog
        open={confirmDisable !== null}
        onOpenChange={(open) => !open && setConfirmDisable(null)}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Pause {confirmDisable?.email}?</AlertDialogTitle>
            <AlertDialogDescription>
              mxr stops checking and sending mail for this account. Mail already on this computer
              stays.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel disabled={disable.isPending}>Cancel</AlertDialogCancel>
            <AlertDialogAction
              variant="destructive"
              disabled={disable.isPending}
              onClick={(event) => {
                event.preventDefault();
                if (confirmDisable?.key) disable.mutate(confirmDisable.key);
              }}
            >
              Pause
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  );
}
