import { AccountMark } from "@/components/AccountMark";
import { useAccountIdentities } from "@/features/accounts/useAccountIdentities";
import { useUiPrefs } from "@/state/uiPrefsStore";

export function OtherAccountLine({ accountId }: { accountId: string }) {
  const scope = useUiPrefs((s) => s.accountScope);
  const accounts = useAccountIdentities();
  const account = accounts.accountsById.get(accountId);
  const elsewhere = scope !== null && scope !== accountId;
  if (!account || !(accounts.several || elsewhere)) return null;
  const identity = accounts.byId.get(accountId);
  return (
    <p
      data-testid="other-account-line"
      className="reader-band type-meta flex items-center gap-2 border-b border-rule-soft py-1.5 text-text-2"
    >
      {identity ? <AccountMark identity={identity} size="header" /> : null}
      <span>
        In {account.name} · {account.email}
        {elsewhere ? " · not the account you're viewing" : null}
      </span>
    </p>
  );
}
