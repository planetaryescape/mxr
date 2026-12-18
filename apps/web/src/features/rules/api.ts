import { apiFetch } from "@/api/client";
import type { components } from "@/api/generated";
import { formatRelative, plural } from "@/lib/format";

export interface RuleForm {
  id?: string | null;
  account_id?: string | null;
  name: string;
  condition: string;
  action: string;
  priority: number;
  enabled: boolean;
}

export interface RuleListItem extends Partial<RuleForm> {
  rule?: string;
  last_fired_at?: string | null;
  fire_count?: number;
  [key: string]: unknown;
}

export function ruleRunLabel(rule: RuleListItem, now = new Date()): string {
  if (!rule.last_fired_at || !rule.fire_count) return "never ran";
  return `ran ${formatRelative(rule.last_fired_at, now)} · ${plural(rule.fire_count, "match", "matches")}`;
}

export function fetchRules() {
  return apiFetch<{ rules: RuleListItem[] }>("/api/v1/platform/rules");
}

export function fetchRuleForm(rule: string) {
  return apiFetch<{ form: RuleForm }>(
    `/api/v1/platform/rules/form?rule=${encodeURIComponent(rule)}`,
  );
}

export interface RuleHistoryEntry {
  rule_id: string;
  rule_name: string;
  message_id: string;
  actions_applied: string[];
  timestamp: string;
  success: boolean;
  error?: string | null;
}

export interface RuleDryRunResult {
  rule_id: string;
  rule_name: string;
  matches: { message_id: string; from: string; subject: string; actions: unknown[] }[];
}

export function fetchRuleHistory(rule: string) {
  return apiFetch<{ entries: RuleHistoryEntry[] }>(
    `/api/v1/platform/rules/history?rule=${encodeURIComponent(rule)}`,
  );
}

export function dryRunRule(rule: string) {
  return apiFetch<{ results: RuleDryRunResult[] }>(
    `/api/v1/platform/rules/dry-run?rule=${encodeURIComponent(rule)}`,
  );
}

export function upsertRuleForm(form: RuleForm, existingRule?: string | null) {
  return apiFetch<{ rule: unknown }>("/api/v1/platform/rules/upsert-form", {
    method: "POST",
    body: {
      existing_rule: existingRule,
      account_id: form.account_id,
      name: form.name,
      condition: form.condition,
      action: form.action,
      priority: form.priority,
      enabled: form.enabled,
    },
  });
}

export function deleteRule(rule: string) {
  return apiFetch<{ ok: boolean }>("/api/v1/platform/rules/delete", {
    method: "POST",
    body: { rule },
  });
}

export type TreatmentMatch = components["schemas"]["RuleTreatmentMatchData"];
export type TreatmentPreview = components["schemas"]["RuleTreatmentPreviewData"];
export function previewTreatment(form: RuleForm, previewToken?: string) {
  return apiFetch<TreatmentPreview>("/api/v1/platform/rules/treatment", {
    method: "POST",
    body: { form: { ...form, id: form.id ?? null }, preview_token: previewToken ?? null },
  });
}

export function ruleActionParts(value: string): string[] | null {
  if (!value.trimStart().startsWith("[")) return value.split(/[;,]/);
  try {
    const parts: unknown = JSON.parse(value);
    return Array.isArray(parts) && parts.every((part) => typeof part === "string") ? parts : null;
  } catch {
    return null;
  }
}

export function hasCategoryActions(action: string) {
  return (
    ruleActionParts(action)?.some((part) => /^\s*(?:add|remove)-category:/i.test(part)) ?? false
  );
}
interface CategoryPreview {
  applied: boolean;
  token?: string | null;
  rule_id: string;
  delete: boolean;
  complete: boolean;
  unavailable: number;
  notice: string;
  matches: {
    message_id: string;
    account_id: string;
    category_id: string;
    category_name: string;
    from: string;
    subject: string;
    before: boolean;
    after: boolean;
    reason: string;
    manual_decision?: boolean | null;
    winner?: string | null;
  }[];
}
export async function previewCategories(
  form: RuleForm,
  previewToken?: string,
  deleteRequested = false,
): Promise<TreatmentPreview> {
  const result = await apiFetch<CategoryPreview>("/api/v1/platform/rules/categories", {
    method: "POST",
    body: {
      form: { ...form, id: form.id ?? null },
      preview_token: previewToken ?? null,
      delete: deleteRequested,
    },
  });
  return {
    applied: result.applied,
    token: result.token,
    rule_id: result.rule_id,
    result: {
      complete: result.complete,
      unavailable: result.unavailable,
      scan_limit: 0,
      notice: result.notice,
      matches: result.matches.map((m) => ({
        message_id: m.message_id,
        account_id: m.account_id,
        category_id: m.category_id,
        category_name: m.category_name,
        from: m.from,
        subject: m.subject,
        reason: m.reason,
        manual_decision: m.manual_decision,
        winner: m.winner,
        before: m.before ? "Assigned" : "Unassigned",
        after: m.after ? "Assigned" : "Unassigned",
        blocked: m.manual_decision != null,
        treatment: null,
      })),
    },
  };
}

export function chooseCategoryAction(action: string, categoryId: string): string {
  const selected = `add-category:${categoryId}`;
  const values = ruleActionParts(action);
  if (!values) return action;
  const parts = values.map((part) => part.trim()).filter(Boolean);
  const index = parts.findIndex(
    (part) =>
      /^(?:add|remove)-category:/i.test(part) &&
      part.slice(part.indexOf(":") + 1).trim() === categoryId,
  );
  if (index >= 0) parts[index] = selected;
  else parts.push(selected);
  return action.trimStart().startsWith("[") ? JSON.stringify(parts) : parts.join(",");
}
