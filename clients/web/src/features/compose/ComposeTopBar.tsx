import { Cloud, MoreHorizontal, RefreshCw, Trash2 } from "lucide-react";

import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { AccountMark } from "@/components/AccountMark";
import { useAccountIdentities } from "@/features/accounts/useAccountIdentities";

import type { RuntimeAccount } from "./api";
import { formatComposeShortcut } from "./session/composeShortcuts";

interface ComposeTopBarProps {
  title: string;
  busy: boolean;
  locked?: boolean;
  canServerSave: boolean;
  recovery?: boolean;
  onRecovery?: () => void;
  onRefresh: () => void;
  onServerSave: () => void;
  onDiscard: () => void;
  accounts: RuntimeAccount[];
  accountId: string;
  onAccountChange: (id: string) => void;
  addresses: string[];
  fromAddress: string;
  onFromChange: (email: string) => void;
}

export function ComposeTopBar({
  title,
  busy,
  locked = busy,
  canServerSave,
  recovery,
  onRecovery,
  onRefresh,
  onServerSave,
  onDiscard,
  accounts,
  accountId,
  onAccountChange,
  addresses,
  fromAddress,
  onFromChange,
}: ComposeTopBarProps) {
  return (
    <header className="shrink-0 border-b border-border" aria-label={title}>
      <div className="mx-auto flex h-11 w-full max-w-[860px] items-center gap-3 px-5">
        <span className="w-12 shrink-0 text-right text-xs text-muted-foreground">From</span>
        <div className="flex min-w-0 flex-1 items-center justify-between gap-2">
          <FromControl
            accounts={accounts}
            value={accountId}
            onChange={onAccountChange}
            addresses={addresses}
            fromAddress={fromAddress}
            onFromChange={onFromChange}
          />
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button variant="ghost" size="icon-sm" aria-label="More compose actions">
                <MoreHorizontal className="size-4" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="w-64">
              <DropdownMenuItem disabled={busy} onSelect={() => onRefresh()}>
                <RefreshCw className="size-3.5" />
                {recovery ? "Open the saved draft" : "Reload draft"}
                <DropdownMenuShortcut className="pointer-coarse:hidden">
                  {formatComposeShortcut("Mod+Shift+r")}
                </DropdownMenuShortcut>
              </DropdownMenuItem>
              {onRecovery ? (
                <DropdownMenuItem disabled={busy} onSelect={() => onRecovery()}>
                  <RefreshCw className="size-3.5" />
                  Open your other text
                </DropdownMenuItem>
              ) : null}
              {canServerSave ? (
                <DropdownMenuItem disabled={busy} onSelect={() => onServerSave()}>
                  <Cloud className="size-3.5" />
                  Save to your mail service
                  <DropdownMenuShortcut className="pointer-coarse:hidden">
                    {formatComposeShortcut("Mod+Shift+s")}
                  </DropdownMenuShortcut>
                </DropdownMenuItem>
              ) : null}
              <DropdownMenuSeparator />
              <DropdownMenuItem
                disabled={locked}
                onSelect={() => onDiscard()}
                className="text-destructive focus:text-destructive"
              >
                <Trash2 className="size-3.5" />
                Discard draft
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      </div>
    </header>
  );
}

export function FromControl({
  accounts,
  value,
  onChange,
  addresses,
  fromAddress,
  onFromChange,
}: {
  accounts: RuntimeAccount[];
  value: string;
  onChange: (id: string) => void;
  addresses: string[];
  fromAddress: string;
  onFromChange: (email: string) => void;
}) {
  const identities = useAccountIdentities();
  if (accounts.length === 0) return null;
  const selected = accounts.find((account) => account.account_id === value) ?? accounts[0];
  const hasAliases = addresses.length > 1;
  const sole = accounts.length === 1 ? selected : undefined;
  const soleChip = sole ? identities.byId.get(sole.account_id) : undefined;

  if (sole && !hasAliases) {
    const senderAddress = fromAddress || sole.email;
    return (
      <span className="flex min-w-0 items-center gap-2">
        {soleChip ? <AccountMark identity={soleChip} size="header" /> : null}
        <span className="min-w-0 truncate text-xs">{sole.name || sole.email}</span>
        <span
          className="min-w-0 truncate text-xs tabular-nums text-muted-foreground sm:max-w-[220px]"
          title={senderAddress}
        >
          {senderAddress}
        </span>
      </span>
    );
  }

  return (
    <div className="flex min-w-0 items-center gap-2">
      {sole ? (
        <span className="flex min-w-0 shrink-0 items-center gap-2">
          {soleChip ? <AccountMark identity={soleChip} size="header" /> : null}
          <span className="max-w-[160px] truncate text-xs">{sole.name || sole.email}</span>
        </span>
      ) : null}
      {accounts.length > 1 ? (
        <Select value={value || accounts[0]?.account_id} onValueChange={onChange}>
          <SelectTrigger
            className="h-8 min-w-0 flex-1 bg-card text-xs sm:w-[180px] sm:flex-none"
            aria-label="Send from account"
          >
            <SelectValue placeholder="Account" />
          </SelectTrigger>
          <SelectContent>
            {accounts.map((account) => {
              const chip = identities.byId.get(account.account_id);
              return (
                <SelectItem key={account.account_id} value={account.account_id}>
                  <span className="flex min-w-0 items-center gap-2">
                    {chip ? <AccountMark identity={chip} /> : null}
                    <span className="truncate">
                      {account.name || account.email} · {account.email}
                    </span>
                  </span>
                </SelectItem>
              );
            })}
          </SelectContent>
        </Select>
      ) : null}
      {hasAliases ? (
        <Select
          value={addresses.includes(fromAddress) ? fromAddress : addresses[0]}
          onValueChange={onFromChange}
        >
          <SelectTrigger
            className="h-8 min-w-0 flex-1 bg-card text-xs sm:w-[200px] sm:flex-none"
            aria-label="Send as address"
          >
            <SelectValue placeholder="From" />
          </SelectTrigger>
          <SelectContent>
            {addresses.map((email) => (
              <SelectItem key={email} value={email}>
                {email}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      ) : null}
    </div>
  );
}
