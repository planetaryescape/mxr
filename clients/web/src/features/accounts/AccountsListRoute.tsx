import { AccountsList, AddAccountButton } from "./AccountsList";
import { Page } from "@/components/Page";

export function AccountsListRoute() {
  return (
    <Page
      title="Accounts"
      description="The mailboxes mxr looks after."
      primary={<AddAccountButton variant="outline" />}
    >
      <AccountsList />
    </Page>
  );
}
