import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate, useParams } from "@tanstack/react-router";
import { Check, Play, Trash2 } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { toast } from "sonner";

import {
  deleteRule,
  dryRunRule,
  fetchRuleForm,
  fetchRuleHistory,
  upsertRuleForm,
  previewTreatment,
  previewCategories,
  hasCategoryActions,
  ruleActionParts,
  type RuleForm,
} from "./api";
import {
  describeRecordedActions,
  describeRuleAction,
  readRuleAction,
  RULE_CHOICES,
  writeRuleAction,
  writeRuleCategory,
  type RuleChoice,
} from "./describeRule";
import { mailActions, runMailActions } from "./ruleActions";
import { Details } from "@/components/Details";
import { FilterSelect } from "@/components/FilterSelect";
import { Page, PageSection } from "@/components/Page";
import {
  PageEmpty,
  PageError,
  PageNote,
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
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { UNDO_WINDOW_MS, undoDeadline } from "@/features/mail-actions/mailUndo";
import { fetchCategories, shellKey, undoMutation } from "@/features/mailbox/api";
import { MODE_NAMES } from "@/features/arrivals/types";
import { fetchAccounts } from "@/features/accounts/api";
import { fetchSearch } from "@/features/search/api";
import { formatRelative, plural } from "@/lib/format";
import { useHeldPending } from "@/hooks/useDelayedPending";

const PARENT = { to: "/rules", label: "Rules" };

const NO_CATEGORY = "none";
const ALL_ACCOUNTS = "all";

const emptyRule: RuleForm = {
  name: "",
  condition: "",
  action: "",
  priority: 100,
  enabled: true,
};

interface PreviewMatch {
  message_id: string;
  from: string;
  subject: string;
  category_id?: string;
  category_name?: string;
  before?: string;
  after?: string;
  reason?: string;
  blocked?: boolean;
}

export function RuleEditorRoute() {
  const { id } = useParams({ from: "/rules/$id" });
  const isNew = id === "new";
  const formQuery = useQuery({
    queryKey: ["rule-form", id],
    queryFn: () => fetchRuleForm(id),
    enabled: !isNew,
    retry: false,
  });
  const formQueryHeld = useHeldPending(formQuery.isPending);

  if (!isNew && (formQuery.isPending || formQueryHeld))
    return (
      <Page title="Rule" parent={PARENT} width="default">
        <PageSkeleton label="Loading rule" />
      </Page>
    );
  if (!isNew && formQuery.isError)
    return (
      <Page title="Rule" parent={PARENT}>
        <PageError
          title="Couldn't load this rule"
          error={formQuery.error}
          onRetry={() => void formQuery.refetch()}
        />
      </Page>
    );
  return <RuleEditor key={id} id={id} saved={isNew ? null : (formQuery.data?.form ?? null)} />;
}

function RuleEditor({ id, saved }: { id: string; saved: RuleForm | null }) {
  const isNew = saved === null;
  const navigate = useNavigate();
  const qc = useQueryClient();
  const [form, setForm] = useState<RuleForm>(saved ?? emptyRule);
  const [applyConfirmOpen, setApplyConfirmOpen] = useState(false);
  const condition = useDebounced(form.condition.trim(), 350);
  const isCategory = hasCategoryActions(form.action) || hasCategoryActions(saved?.action ?? "");
  const [deletePreview, setDeletePreview] = useState(false);
  const [deleteOpen, setDeleteOpen] = useState(false);
  const isSorting =
    isCategory ||
    (ruleActionParts(form.action) ?? []).some((action) =>
      action.trim().toLowerCase().startsWith("treatment:"),
    );
  const sortingForm = useDebounced(form, 350);
  const sortingDraftPending = sortingForm !== form;
  const categories = useQuery({ queryKey: ["rule-categories"], queryFn: () => fetchCategories() });
  const accounts = useQuery({ queryKey: ["rule-accounts"], queryFn: fetchAccounts });
  const sortingPreview = useQuery({
    queryKey: ["rule-treatment-preview", sortingForm, deletePreview],
    queryFn: () =>
      isCategory
        ? previewCategories(sortingForm, undefined, deletePreview)
        : previewTreatment(sortingForm),
    enabled:
      isSorting &&
      Boolean(
        (isCategory || sortingForm.account_id) &&
        sortingForm.name.trim() &&
        sortingForm.condition.trim(),
      ),
    retry: false,
  });
  const usesSavedRule = !isNew && condition === saved.condition.trim();

  const preview = useQuery({
    queryKey: ["rule-preview", usesSavedRule ? `saved:${id}` : `query:${condition}`],
    queryFn: async (): Promise<PreviewMatch[]> => {
      if (usesSavedRule) {
        const response = await dryRunRule(id);
        return response.results.flatMap((result) => result.matches);
      }
      const search = await fetchSearch({ q: condition, limit: 50, scope: "messages" });
      return search.groups
        .flatMap((group) => group.rows)
        .map((row) => ({ message_id: row.id, from: row.sender, subject: row.subject }));
    },
    enabled: condition.length > 0 && !isSorting,
  });
  const history = useQuery({
    queryKey: ["rule-history", id],
    queryFn: () => fetchRuleHistory(id),
    enabled: !isNew,
  });
  const historyHeld = useHeldPending(history.isPending);
  const save = useMutation({
    mutationFn: (submitted: RuleForm) => upsertRuleForm(submitted, isNew ? null : id),
    onSuccess: async (_, submitted) => {
      toast.success(`Saved ${submitted.name}`);
      void qc.invalidateQueries({ queryKey: ["rules"] });
      void qc.invalidateQueries({ queryKey: ["rule-form"] });
      void qc.invalidateQueries({ queryKey: ["rule-preview"] });
      void qc.invalidateQueries({ queryKey: ["rule-treatment-preview"] });
      if (isNew || submitted.name !== id)
        await navigate({ to: "/rules/$id", params: { id: submitted.name } });
    },
    onError: (error) => toast.error("Couldn't save the rule", { description: error.message }),
  });
  const remove = useMutation({
    mutationFn: () => deleteRule(id),
    onSuccess: async () => {
      toast.success(`Deleted ${id}`);
      void qc.invalidateQueries({ queryKey: ["rules"] });
      await navigate({ to: "/rules" });
    },
    onError: (error) => toast.error("Couldn't delete the rule", { description: error.message }),
  });

  const shownPreview = isSorting ? sortingPreview : preview;
  const shownPreviewHeld = useHeldPending(shownPreview.isPending);
  const matches: PreviewMatch[] = isSorting
    ? (sortingPreview.data?.result.matches ?? [])
    : (preview.data ?? []);
  const messageCount = new Set(matches.map((match) => match.message_id)).size;
  const parsedActions = mailActions(form.action);
  const applySorting = useMutation({
    mutationFn: async () => {
      const token = sortingPreview.data?.token;
      if (sortingDraftPending) throw new Error("Wait for the list to finish updating");
      if (!token) throw new Error("Wait for the list of messages first");
      return isCategory
        ? previewCategories(form, token, deletePreview)
        : previewTreatment(form, token);
    },
    onSuccess: async (response) => {
      setApplyConfirmOpen(false);
      toast.success(
        isCategory
          ? deletePreview
            ? "Deleted the rule and updated its categories"
            : "Saved the rule and updated its categories"
          : `Sorted ${plural(response.result.matches.length, "message")}`,
      );
      void qc.invalidateQueries({ queryKey: ["rules"] });
      void qc.invalidateQueries({ queryKey: ["rule-form"] });
      void qc.invalidateQueries({ queryKey: ["rule-treatment-preview"] });
      void qc.invalidateQueries({ queryKey: shellKey });
      if (deletePreview) {
        await navigate({ to: "/rules" });
        return;
      }
      if (response.rule_id) await navigate({ to: "/rules/$id", params: { id: response.rule_id } });
    },
    onError: (error) =>
      toast.error(isCategory ? "Couldn't update the categories" : "Couldn't sort these messages", {
        description: error.message,
      }),
  });
  const applyNow = useMutation({
    mutationFn: async () => {
      if (!parsedActions) throw new Error("This rule can only run on new mail");
      const ids = matches.map((match) => match.message_id);
      if (ids.length === 0) throw new Error("No messages match this rule");
      return runMailActions(parsedActions, ids);
    },
    onSuccess: (response) => {
      setApplyConfirmOpen(false);
      const count = response.result?.succeeded ?? 0;
      const mutationId = response.result?.mutation_id;
      const expiresAt = undoDeadline();
      toast.success(`Applied to ${plural(count, "message")}`, {
        duration: mutationId ? UNDO_WINDOW_MS : undefined,
        action: mutationId
          ? {
              label: "Undo",
              onClick: () => {
                undoMutation(mutationId, expiresAt)
                  .then(() => {
                    toast.success("Undone");
                    void qc.invalidateQueries({ queryKey: ["mailbox"] });
                    void qc.invalidateQueries({ queryKey: shellKey });
                  })
                  .catch((error: Error) =>
                    toast.error("Couldn't undo", { description: error.message }),
                  );
              },
            }
          : undefined,
      });
    },
    onError: (error) => toast.error("Couldn't apply the rule", { description: error.message }),
    onSettled: () => {
      void qc.invalidateQueries({ queryKey: ["mailbox"] });
      void qc.invalidateQueries({ queryKey: shellKey });
      void qc.invalidateQueries({ queryKey: ["rule-preview"] });
      void qc.invalidateQueries({ queryKey: ["rule-treatment-preview"] });
    },
  });

  const categoryName = (categoryId: string) =>
    categories.data?.find((category) => category.id === categoryId)?.name;
  const ruleText = describeRuleAction(form.action, categoryName);
  const chosen = readRuleAction(form.action);
  const choices: readonly (readonly [RuleChoice, string])[] = [
    ...(chosen.choice === "none"
      ? [["none", chosen.categoryId ? "Nothing else" : "Choose what happens"] as const]
      : []),
    ...(chosen.choice === "other"
      ? [["other", ruleText || "Written out in Details"] as const]
      : []),
    ...RULE_CHOICES,
  ];
  const missingName = (chosen.choice === "label" || chosen.choice === "move") && !chosen.name;

  const canSave = Boolean(
    form.name.trim() &&
    form.condition.trim() &&
    form.action.trim() &&
    !missingName &&
    (!isSorting || isCategory || form.account_id),
  );

  return (
    <Page
      parent={PARENT}
      title={isNew ? "New rule" : saved.name}
      description="See which messages a rule changes before you save it."
      overflow={
        isNew
          ? []
          : [
              {
                label: "Delete",
                icon: Trash2,
                destructive: true,
                disabled: remove.isPending,
                onSelect: () => setDeleteOpen(true),
              },
            ]
      }
      primary={
        <Button
          size="sm"
          onClick={() => {
            if (isCategory) {
              setDeletePreview(false);
              setApplyConfirmOpen(true);
            } else save.mutate(form);
          }}
          disabled={!canSave || save.isPending || applySorting.isPending || applyNow.isPending}
        >
          <Check className="size-3" />
          {isNew ? "Save rule" : "Save changes"}
        </Button>
      }
    >
      <AlertDialog open={deleteOpen} onOpenChange={setDeleteOpen}>
        <AlertDialogContent yesNo>
          <AlertDialogHeader>
            <AlertDialogTitle>Delete {saved?.name}?</AlertDialogTitle>
            <AlertDialogDescription>
              {isCategory
                ? "You will see which messages leave its categories before anything changes."
                : "The rule stops running. Mail it already changed stays as it is."}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Cancel</AlertDialogCancel>
            <AlertDialogAction
              variant="destructive"
              onClick={() => {
                if (isCategory) {
                  setDeletePreview(true);
                  setApplyConfirmOpen(true);
                } else remove.mutate();
              }}
            >
              Delete rule
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
      <div className="grid gap-x-10 lg:grid-cols-[minmax(0,22rem)_minmax(0,1fr)]">
        <PageSection title="Rule">
          <fieldset
            className="space-y-4"
            disabled={save.isPending || applySorting.isPending || applyNow.isPending}
          >
            <Field label="Name" htmlFor="rule-name">
              <Input
                id="rule-name"
                autoFocus={isNew}
                value={form.name}
                onChange={(event) => setForm({ ...form, name: event.target.value })}
                placeholder="Archive newsletters"
                className="text-sm"
              />
            </Field>
            <Field
              label="When a message matches"
              htmlFor="rule-condition"
              hint={
                !isCategory && isSorting
                  ? "Use a sender, a recipient or a subject, for example from:news@example.com or subject:weekly."
                  : "Write it as a search, for example from:news@example.com or subject:invoice."
              }
            >
              <Input
                id="rule-condition"
                value={form.condition}
                onChange={(event) => setForm({ ...form, condition: event.target.value })}
                placeholder="from:news@example.com"
                className="text-sm"
              />
            </Field>
            <Choice label="Do this">
              <FilterSelect
                label="Do this"
                value={chosen.choice}
                onChange={(choice) =>
                  setForm({ ...form, action: writeRuleAction(form.action, choice, chosen.name) })
                }
                options={choices}
                className="w-full"
              />
            </Choice>
            {chosen.choice === "label" || chosen.choice === "move" ? (
              <Field label={chosen.choice === "label" ? "Label" : "Folder"} htmlFor="rule-label">
                <Input
                  id="rule-label"
                  value={chosen.name}
                  onChange={(event) =>
                    setForm({
                      ...form,
                      action: writeRuleAction(form.action, chosen.choice, event.target.value),
                    })
                  }
                  placeholder={chosen.choice === "label" ? "Receipts" : "Projects"}
                  className="text-sm"
                />
              </Field>
            ) : null}
            {(categories.data?.length ?? 0) > 0 ? (
              <Choice label="Also put it in a category">
                <FilterSelect
                  label="Also put it in a category"
                  value={chosen.categoryId ?? NO_CATEGORY}
                  onChange={(value) =>
                    setForm({
                      ...form,
                      action: writeRuleCategory(form.action, value === NO_CATEGORY ? null : value),
                    })
                  }
                  options={[
                    [NO_CATEGORY, "No category"],
                    ...(categories.data ?? []).map(
                      (category) => [category.id, category.name] as const,
                    ),
                  ]}
                  className="w-full"
                />
              </Choice>
            ) : null}
            <Choice
              label="Account"
              hint={
                isSorting && !isCategory && !form.account_id
                  ? "Choose one account to sort its mail."
                  : undefined
              }
            >
              <FilterSelect
                label="Account"
                value={form.account_id ?? ALL_ACCOUNTS}
                onChange={(value) =>
                  setForm({ ...form, account_id: value === ALL_ACCOUNTS ? null : value })
                }
                options={[
                  ...(isCategory || !saved?.account_id
                    ? [[ALL_ACCOUNTS, "All accounts"] as const]
                    : []),
                  ...(accounts.data?.accounts ?? []).map(
                    (account) => [account.account_id, account.name] as const,
                  ),
                ]}
                className="w-full"
              />
            </Choice>
            <div className="flex min-h-11 items-center justify-between gap-4">
              <label htmlFor="rule-enabled" className="type-body text-text-1">
                Run on new mail
              </label>
              <Switch
                id="rule-enabled"
                checked={form.enabled}
                onCheckedChange={(enabled) => setForm({ ...form, enabled })}
              />
            </div>
            <Details>
              <div className="space-y-4">
                <Field
                  label="Action, written out"
                  htmlFor="rule-action"
                  hint="Separate steps with a comma, for example mark-read,label:Receipts,archive."
                >
                  <Input
                    id="rule-action"
                    value={form.action}
                    onChange={(event) => setForm({ ...form, action: event.target.value })}
                    placeholder="mark-read,archive"
                    className="text-sm"
                  />
                </Field>
                <Field
                  label="Order"
                  htmlFor="rule-priority"
                  hint="Rules with a lower number run first."
                >
                  <Input
                    id="rule-priority"
                    type="number"
                    value={form.priority}
                    onChange={(event) => setForm({ ...form, priority: Number(event.target.value) })}
                    className="w-24 text-sm"
                  />
                </Field>
              </div>
            </Details>
          </fieldset>
        </PageSection>
        <div className="min-w-0">
          <PageSection
            title="Messages this rule changes"
            description={
              condition.length === 0
                ? undefined
                : isSorting
                  ? "Messages you sorted yourself stay where you put them."
                  : "Nothing changes until you apply the rule."
            }
            actions={
              isCategory || matches.length > 0 ? (
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => setApplyConfirmOpen(true)}
                  disabled={
                    (isSorting
                      ? !sortingPreview.data?.token ||
                        sortingPreview.isFetching ||
                        sortingDraftPending
                      : !parsedActions) ||
                    (!isCategory && matches.length === 0) ||
                    applyNow.isPending ||
                    applySorting.isPending ||
                    save.isPending
                  }
                >
                  <Play className="size-3" />
                  Apply to {plural(messageCount, "message")}
                </Button>
              ) : undefined
            }
          >
            {isSorting && sortingPreview.data && !sortingPreview.data.result.complete ? (
              <PageNote>
                {`Only the newest ${sortingPreview.data.result.scan_limit.toLocaleString()} messages were checked.`}
              </PageNote>
            ) : null}
            {!isSorting && !parsedActions && form.action.trim() ? (
              <PageNote>
                This rule runs on new mail only. You can&apos;t apply it from here.
              </PageNote>
            ) : null}
            {condition.length === 0 ? (
              <PageEmpty
                title="No messages yet"
                body="Say which messages the rule is for, and they appear here."
              />
            ) : shownPreview.isPending || shownPreviewHeld ? (
              <PageSkeleton rows={5} label="Finding messages" />
            ) : shownPreview.isError ? (
              <PageError
                title="Couldn't find the messages"
                error={shownPreview.error}
                onRetry={() => void shownPreview.refetch()}
              />
            ) : matches.length === 0 ? (
              <PageEmpty
                title="No messages match"
                body="The rule would change nothing you have now. It can still act on new mail."
              />
            ) : (
              <>
                {ruleText ? (
                  <p className="type-body mb-2 text-text-2">
                    {ruleText}: {plural(messageCount, "message")}.
                  </p>
                ) : null}
                <RuledList label="Matching messages">
                  {(isSorting ? matches : matches.slice(0, 50)).map((match) => (
                    <RuledRow
                      key={`${match.message_id}-${match.category_id ?? "sorting"}`}
                      title={match.subject.trim() || "(no subject)"}
                      meta={[match.from, describeMove(match)].filter(Boolean).join(" · ")}
                    />
                  ))}
                </RuledList>
              </>
            )}
            {isSorting && sortingPreview.data ? (
              <Details className="mt-3">
                <div className="type-meta max-w-[65ch] space-y-2 text-text-2">
                  <p>{sortingPreview.data.result.notice}</p>
                  {matches.map((match) =>
                    match.reason ? (
                      <p key={`${match.message_id}-${match.category_id ?? "sorting"}`}>
                        {match.subject.trim() || "(no subject)"}: {match.reason}
                      </p>
                    ) : null,
                  )}
                </div>
              </Details>
            ) : null}
          </PageSection>
          {!isNew ? (
            <PageSection title="History" description="What this rule did lately.">
              {history.isPending || historyHeld ? (
                <PageSkeleton rows={3} label="Loading history" />
              ) : history.isError ? (
                <PageError
                  title="Couldn't load the history"
                  error={history.error}
                  onRetry={() => void history.refetch()}
                />
              ) : history.data.entries.length === 0 ? (
                <p className="type-body text-text-2">
                  This rule has not run yet. Each time it changes a message, it is listed here.
                </p>
              ) : (
                <RuledList label="Rule history">
                  {groupRuns(history.data.entries).map(({ entry, count }) => (
                    <RuledRow
                      key={`${entry.timestamp}-${entry.message_id}`}
                      title={
                        describeRecordedActions(entry.actions_applied, categoryName) ||
                        "Changed nothing"
                      }
                      meta={entry.error ?? plural(count, "message")}
                      aside={
                        <span className={entry.success ? undefined : "text-danger"}>
                          {entry.success ? formatRelative(entry.timestamp) : "Failed"}
                        </span>
                      }
                    />
                  ))}
                </RuledList>
              )}
            </PageSection>
          ) : null}
        </div>
      </div>
      <AlertDialog open={applyConfirmOpen} onOpenChange={setApplyConfirmOpen}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Apply to {plural(messageCount, "message")}?</AlertDialogTitle>
            <AlertDialogDescription>
              {isSorting
                ? isCategory
                  ? deletePreview
                    ? "Deletes the rule and takes these messages out of its categories."
                    : "Saves the rule and updates the categories of the messages listed. Categories you chose yourself stay."
                  : "Saves the rule and sorts the messages listed. Messages you sorted yourself stay where they are."
                : `${ruleText}. This changes only the messages listed, and you can undo it.`}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel disabled={applyNow.isPending || applySorting.isPending}>
              Cancel
            </AlertDialogCancel>
            <AlertDialogAction
              disabled={
                applyNow.isPending ||
                applySorting.isPending ||
                (isSorting &&
                  (!sortingPreview.data?.token || sortingPreview.isFetching || sortingDraftPending))
              }
              onClick={(event) => {
                event.preventDefault();
                if (isSorting) applySorting.mutate();
                else applyNow.mutate();
              }}
            >
              Apply now
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </Page>
  );
}

function useDebounced<T>(value: T, ms: number): T {
  const [debounced, setDebounced] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setDebounced(value), ms);
    return () => clearTimeout(timer);
  }, [value, ms]);
  return debounced;
}

function describeMove(match: PreviewMatch): string | null {
  if (!match.after) return null;
  if (match.blocked) return "stays, you chose this yourself";
  if (match.category_name)
    return match.after === "Assigned"
      ? `goes in ${match.category_name}`
      : `leaves ${match.category_name}`;
  const to = Object.entries(MODE_NAMES).find(([mode]) => mode === match.after)?.[1] ?? match.after;
  return match.before === match.after ? `already in ${to}` : `moves to ${to}`;
}

type RuleRun = Awaited<ReturnType<typeof fetchRuleHistory>>["entries"][number];

function groupRuns(entries: readonly RuleRun[]): { entry: RuleRun; count: number }[] {
  const runs = new Map<string, { entry: RuleRun; count: number }>();
  for (const entry of entries) {
    const key = JSON.stringify([
      formatRelative(entry.timestamp),
      entry.actions_applied,
      entry.success,
      entry.error,
    ]);
    const run = runs.get(key);
    if (run) run.count += 1;
    else runs.set(key, { entry, count: 1 });
  }
  return [...runs.values()];
}

function Choice({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return (
    <div className="space-y-1.5">
      <p aria-hidden className="type-body text-text-1">
        {label}
      </p>
      {children}
      {hint ? <p className="type-meta text-text-2">{hint}</p> : null}
    </div>
  );
}

function Field({
  label,
  htmlFor,
  hint,
  children,
}: {
  label: string;
  htmlFor: string;
  hint?: string;
  children: ReactNode;
}) {
  return (
    <div className="space-y-1.5">
      <label htmlFor={htmlFor} className="type-body block text-text-1">
        {label}
      </label>
      {children}
      {hint ? <p className="type-meta text-text-2">{hint}</p> : null}
    </div>
  );
}
