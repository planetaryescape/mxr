import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { Plus, Trash2, Workflow } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";

import {
  hasCategoryActions,
  deleteRule,
  fetchRules,
  ruleRunLabel,
  upsertRuleForm,
  type RuleForm,
  type RuleListItem,
} from "./api";
import { describeRuleAction } from "./describeRule";
import { Page } from "@/components/Page";
import { PageEmpty, PageError, PageSkeleton, RuledList, RuledRow } from "@/components/PageParts";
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
import { Switch } from "@/components/ui/switch";
import { fetchCategories } from "@/features/mailbox/api";
import { useHeldPending } from "@/hooks/useDelayedPending";

export function RulesListRoute() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  const rules = useQuery({ queryKey: ["rules"], queryFn: fetchRules });
  const rulesHeld = useHeldPending(rules.isPending);
  const remove = useMutation({
    mutationFn: async (name: string) => {
      const rule = rules.data?.rules.find((r) => ruleName(r) === name);
      if (rule && hasCategoryActions(ruleForm(rule).action)) {
        await navigate({ to: "/rules/$id", params: { id: name } });
        return;
      }
      return deleteRule(name);
    },
    onSuccess: (_result, name) => {
      const rule = rules.data?.rules.find((r) => ruleName(r) === name);
      if (rule && hasCategoryActions(ruleForm(rule).action)) {
        setConfirmDelete(null);
        return;
      }
      toast.success(`Deleted ${name}`);
      setConfirmDelete(null);
      void qc.invalidateQueries({ queryKey: ["rules"] });
    },
    onError: (error) => toast.error("Couldn't delete the rule", { description: error.message }),
  });
  const toggle = useMutation({
    mutationFn: async ({ rule, enabled }: { rule: RuleListItem; enabled: boolean }) => {
      if (hasCategoryActions(ruleForm(rule).action)) {
        await navigate({ to: "/rules/$id", params: { id: ruleName(rule) } });
        return;
      }
      await upsertRuleForm({ ...ruleForm(rule), enabled }, ruleName(rule));
    },
    onSuccess: (_result, { rule, enabled }) => {
      if (hasCategoryActions(ruleForm(rule).action)) return;
      toast.success(`${ruleName(rule)} ${enabled ? "is on" : "is off"}`);
      void qc.invalidateQueries({ queryKey: ["rules"] });
    },
    onError: (error, { rule }) =>
      toast.error(`Couldn't change ${ruleName(rule)}`, { description: error.message }),
  });
  const categories = useQuery({ queryKey: ["rule-categories"], queryFn: () => fetchCategories() });
  const categoryName = (id: string) =>
    categories.data?.find((category) => category.id === id)?.name;
  const rows = rules.data?.rules ?? [];

  return (
    <Page
      title="Rules"
      description="What happens to new mail as it arrives."
      primary={
        rows.length > 0 ? (
          <Button size="sm" variant="outline" asChild>
            <Link to="/rules/$id" params={{ id: "new" }}>
              <Plus className="size-3" />
              New rule
            </Link>
          </Button>
        ) : undefined
      }
    >
      {rules.isPending || rulesHeld ? (
        <PageSkeleton label="Loading rules" />
      ) : rules.isError ? (
        <PageError
          title="Couldn't load your rules"
          error={rules.error}
          onRetry={() => void rules.refetch()}
        />
      ) : rows.length === 0 ? (
        <PageEmpty
          icon={Workflow}
          title="No rules yet"
          body="A rule sorts, labels or archives new mail for you. You see what it would change before you save it."
          action={
            <Button size="sm" variant="outline" asChild>
              <Link to="/rules/$id" params={{ id: "new" }}>
                Create a rule
              </Link>
            </Button>
          }
        />
      ) : (
        <RuledList label="Rules">
          {rows
            .toSorted((a, b) => (a.priority ?? 0) - (b.priority ?? 0))
            .map((rule) => {
              const name = ruleName(rule);
              const enabled = rule.enabled !== false;
              return (
                <RuledRow
                  key={`${name}-${rule.priority ?? 0}`}
                  title={<span className={enabled ? undefined : "text-text-2"}>{name}</span>}
                  meta={`${rule.condition ?? "Some mail"} · ${describeRuleAction(rule.action ?? "", categoryName) || "Set up outside this page"}`}
                  aside={
                    <span className="max-sm:hidden">{enabled ? ruleRunLabel(rule) : "off"}</span>
                  }
                  onOpen={() => void navigate({ to: "/rules/$id", params: { id: name } })}
                  openLabel={`Edit ${name}`}
                  actions={
                    <>
                      <Switch
                        checked={enabled}
                        onCheckedChange={(next) => toggle.mutate({ rule, enabled: next })}
                        disabled={toggle.isPending || !canPersistRule(rule)}
                        aria-label={`Run ${name}`}
                      />
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        disabled={remove.isPending}
                        aria-label={`Delete ${name}`}
                        onClick={() => setConfirmDelete(name)}
                      >
                        <Trash2 className="size-3.5" />
                      </Button>
                    </>
                  }
                />
              );
            })}
        </RuledList>
      )}
      <AlertDialog
        open={confirmDelete !== null}
        onOpenChange={(open) => !open && setConfirmDelete(null)}
      >
        <AlertDialogContent yesNo>
          <AlertDialogHeader>
            <AlertDialogTitle>Delete {confirmDelete}?</AlertDialogTitle>
            <AlertDialogDescription>
              The rule stops running. Mail it already changed stays as it is.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel disabled={remove.isPending}>Cancel</AlertDialogCancel>
            <AlertDialogAction
              variant="destructive"
              disabled={remove.isPending}
              onClick={(event) => {
                event.preventDefault();
                if (confirmDelete) remove.mutate(confirmDelete);
              }}
            >
              Delete rule
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </Page>
  );
}

function ruleName(rule: RuleListItem): string {
  return rule.name || rule.id;
}

function ruleForm(rule: RuleListItem): RuleForm {
  return {
    name: ruleName(rule),
    condition: String(rule.condition ?? ""),
    action: String(rule.action ?? ""),
    priority: Number(rule.priority ?? 100),
    enabled: rule.enabled !== false,
  };
}

function canPersistRule(rule: RuleListItem): boolean {
  const form = ruleForm(rule);
  return Boolean(form.name.trim() && form.condition.trim() && form.action.trim());
}
