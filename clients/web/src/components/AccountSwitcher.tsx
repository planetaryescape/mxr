import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { Check, ChevronsUpDown, Layers, Settings2, UserPlus } from "lucide-react";
import { useEffect } from "react";

import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { AccountMark, AccountStrip } from "@/components/AccountMark";
import { fetchAccounts } from "@/features/accounts/api";
import { useAccountIdentities } from "@/features/accounts/useAccountIdentities";
import { initials } from "@/lib/format";
import { cn } from "@/lib/utils";
import { useUiPrefs } from "@/state/uiPrefsStore";
import { SyncHealthDot } from "@/features/freshness/AccountSyncHealth";
import { isRestoredProfile, useRecoveryStatus } from "@/features/recovery/RecoveryNotice";

export function AccountSwitcher({ collapsed = false }: { collapsed?: boolean }) {
  const accounts = useQuery({ queryKey: ["accounts"], queryFn: fetchAccounts, staleTime: 60_000 });
  const recoveryStatus = useRecoveryStatus();
  const scope = useUiPrefs((s) => s.accountScope);
  const setScope = useUiPrefs((s) => s.setAccountScope);
  const identities = useAccountIdentities();
  const rows = (accounts.data?.accounts ?? []).filter(
    (row) => row.enabled !== false || isRestoredProfile(recoveryStatus.data),
  );
  const scoped = rows.find((row) => row.account_id === scope);
  const title = scoped
    ? scoped.name || scoped.email
    : rows.length > 1
      ? "All accounts"
      : (rows[0]?.name ?? "mxr");
  useEffect(() => {
    if (
      scope &&
      accounts.isSuccess &&
      (recoveryStatus.isSuccess || recoveryStatus.isError) &&
      !scoped
    )
      setScope(null);
  }, [
    accounts.isSuccess,
    recoveryStatus.isError,
    recoveryStatus.isSuccess,
    scope,
    scoped,
    setScope,
  ]);
  const triggerAccount = scoped ?? (rows.length === 1 ? rows[0] : undefined);
  const triggerIdentity = triggerAccount
    ? identities.byId.get(triggerAccount.account_id)
    : undefined;
  const subtitle = scoped
    ? scoped.email
    : rows.length > 1
      ? `${rows.length} accounts`
      : (rows[0]?.email ?? "");

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="ghost"
          className={cn(
            "h-10 w-full justify-start gap-2 px-2 text-left",
            collapsed && "justify-center px-0",
          )}
        >
          <span className="sr-only">Switch account:</span>{" "}
          {triggerIdentity ? (
            <AccountMark
              identity={triggerIdentity}
              size="header"
              decorative={!collapsed}
              className="h-7 min-w-7 justify-center"
            />
          ) : (
            <span
              aria-hidden="true"
              className="grid size-7 shrink-0 place-items-center rounded-md bg-primary-muted text-xs font-semibold text-primary"
            >
              {scoped || rows.length === 1 ? initials(title) : <Layers className="size-3.5" />}
            </span>
          )}
          {collapsed ? (
            triggerIdentity ? null : (
              <span className="sr-only">{title}</span>
            )
          ) : (
            <>
              <span className="min-w-0 flex-1">
                <span className="block truncate text-sm font-semibold leading-tight">{title}</span>
                {subtitle ? (
                  <>
                    {" "}
                    <span className="block truncate text-xs tabular-nums text-muted-foreground">
                      {subtitle}
                    </span>
                  </>
                ) : null}
              </span>
              <ChevronsUpDown
                aria-hidden="true"
                className="size-3.5 shrink-0 text-muted-foreground"
              />
            </>
          )}
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" className="w-64">
        <DropdownMenuLabel className="text-xs font-semibold text-muted-foreground">
          Show mail from
        </DropdownMenuLabel>
        {accounts.isLoading ? (
          <DropdownMenuItem disabled>Loading accounts…</DropdownMenuItem>
        ) : null}
        {rows.length > 1 ? (
          <DropdownMenuItem onSelect={() => setScope(null)}>
            <Layers className="size-3.5" />
            <span className="flex-1">All accounts</span>
            {identities.several ? (
              <AccountStrip
                items={rows.flatMap((row) => {
                  const identity = identities.byId.get(row.account_id);
                  return identity ? [{ accountId: row.account_id, slot: identity.slot }] : [];
                })}
              />
            ) : null}
            {scope === null ? <Check className="size-3.5 text-primary" /> : null}
          </DropdownMenuItem>
        ) : null}
        {rows.map((row) => {
          const chip = identities.byId.get(row.account_id);
          return (
            <DropdownMenuItem key={row.account_id} onSelect={() => setScope(row.account_id)}>
              {chip ? (
                <AccountMark identity={chip} decorative />
              ) : (
                <span
                  aria-hidden="true"
                  className="grid size-5 place-items-center rounded-sm bg-muted text-xs tabular-nums"
                >
                  {initials(row.name || row.email)}
                </span>
              )}
              <span className="min-w-0 flex-1">
                <span className="block truncate">{row.name || row.email}</span>
                <span className="block truncate text-xs tabular-nums text-muted-foreground">
                  {row.email}
                </span>
              </span>
              <SyncHealthDot accountId={row.account_id} />
              {scope === row.account_id || (scope === null && rows.length === 1) ? (
                <Check className="size-3.5 text-primary" />
              ) : null}
            </DropdownMenuItem>
          );
        })}
        <DropdownMenuSeparator />
        <DropdownMenuItem asChild>
          <Link to="/accounts">
            <Settings2 className="size-3.5" /> Manage accounts
          </Link>
        </DropdownMenuItem>
        <DropdownMenuItem asChild>
          <Link to="/accounts/$key" params={{ key: "new" }}>
            <UserPlus className="size-3.5" /> Add account
          </Link>
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
