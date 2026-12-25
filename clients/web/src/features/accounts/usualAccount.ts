export interface AccountChoice {
  account_id: string;
  enabled: boolean;
  is_default: boolean;
}

export function usualAccountId(
  accounts: readonly AccountChoice[] | undefined,
  scope: string | null = null,
): string | null {
  if (!accounts) return null;
  const chosen =
    accounts.find((account) => account.account_id === scope) ??
    accounts.find((account) => account.enabled && account.is_default) ??
    accounts.find((account) => account.enabled) ??
    accounts[0];
  return chosen?.account_id ?? null;
}
