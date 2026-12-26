import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { toast } from "sonner";

import { LlmRoutesPanel } from "./LlmRoutesPanel";
import { Field, SettingGroup, ToggleSetting } from "./settingsParts";
import { mxr } from "@/api/client";
import { isGistQuery } from "@/features/thread/context/api";
import { Details } from "@/components/Details";
import { PageError, PageSkeleton } from "@/components/PageParts";
import { Alert } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { useHeldPending } from "@/hooks/useDelayedPending";
import type { components } from "@/api/generated";

export type LlmConfig = components["schemas"]["LlmConfigData"];

type LlmOverrideKey = (typeof llmOverrideFeatures)[number]["key"];
type LlmOverrideConfig = components["schemas"]["LlmOverrideData"];

type LlmStatus = components["schemas"]["LlmStatusSnapshot"];

const defaultLlmConfig: LlmConfig = {
  enabled: false,
  base_url: "http://localhost:11434/v1",
  model: "qwen2.5:3b-instruct",
  compose_model: null,
  models: [],
  api_key_env: "",
  context_window: 8192,
  request_timeout_secs: 120,
  allow_cloud_relationship_data: false,
  overrides: emptyLlmOverrides(),
};

const llmOverrideFeatures = [
  { key: "summarize", label: "Summaries" },
  { key: "relationship_summary", label: "Summaries of people" },
  { key: "commitments", label: "Promises" },
] as const;

export function LlmSettingsSection() {
  const qc = useQueryClient();
  const config = useQuery({
    queryKey: ["llm-config"],
    queryFn: () => mxr().get("/api/v1/platform/llm/config"),
  });
  const status = useQuery({
    queryKey: ["llm-status"],
    queryFn: () => mxr().get("/api/v1/platform/llm/status"),
  });
  const [edits, setEdits] = useState<Partial<LlmConfig>>({});
  const currentStatus = status.data?.status;
  const configUnsupported = config.isError && isNotFoundError(config.error);
  const saved = config.data?.config
    ? normalizeLlmConfig(config.data.config)
    : configUnsupported && currentStatus
      ? llmConfigFromStatus(currentStatus)
      : null;
  const held = useHeldPending(saved === null);

  const save = useMutation({
    mutationFn: (body: LlmConfig) => mxr().post("/api/v1/platform/llm/config", { body }),
    onSuccess: (response) => {
      qc.setQueryData(["llm-config"], response);
      toast.success("Saved");
      void qc.invalidateQueries({ queryKey: ["compose-models"] });
      void qc.invalidateQueries({ queryKey: ["llm-status"] });
      void qc.invalidateQueries({ predicate: isGistQuery });
    },
    onError: (error) =>
      toast.error("Couldn't save that", {
        description: isNotFoundError(error) ? UPDATE_FIRST : error.message,
      }),
  });

  if (config.isError && !configUnsupported) {
    return (
      <PageError
        title="Couldn't load these settings"
        error={config.error}
        onRetry={() => void config.refetch()}
      />
    );
  }
  if (!saved || held) return <PageSkeleton rows={4} label="Loading settings" />;

  const shown = save.isPending ? save.variables : saved;
  const draft: LlmConfig = { ...saved, ...edits };
  const edit = (patch: Partial<LlmConfig>) => setEdits((current) => ({ ...current, ...patch }));
  const isValid =
    draft.base_url.trim().length > 0 &&
    draft.model.trim().length > 0 &&
    draft.context_window > 0 &&
    draft.request_timeout_secs > 0;

  return (
    <div>
      {configUnsupported ? (
        <Alert variant="warning" className="type-body mb-4">
          {UPDATE_FIRST}
        </Alert>
      ) : null}
      <ToggleSetting
        id="llm-enabled"
        label="Summaries and writing help"
        description="Turns on summaries, briefings, drafts, and questions about your mail."
        checked={shown.enabled}
        disabled={configUnsupported || save.isPending}
        onChange={(enabled) => save.mutate({ ...saved, enabled })}
      />
      <ToggleSetting
        id="llm-allow-cloud-relationship-data"
        label="Use details about people"
        description="Lets a model on the internet read what mxr knows about your contacts and promises. A model on this computer never needs this."
        checked={shown.allow_cloud_relationship_data ?? false}
        disabled={configUnsupported || save.isPending}
        onChange={(allow_cloud_relationship_data) =>
          save.mutate({ ...saved, allow_cloud_relationship_data })
        }
      />

      <form
        className="mt-8"
        onSubmit={(event) => {
          event.preventDefault();
          if (!isValid || configUnsupported) return;
          save.mutate(draft, { onSuccess: () => setEdits({}) });
        }}
      >
        <SettingGroup label="Model" description={modelState(currentStatus)}>
          <div className="grid gap-4 py-4 sm:grid-cols-2">
            <Field label="Name" htmlFor="llm-model">
              <Input
                id="llm-model"
                autoComplete="off"
                autoCapitalize="none"
                spellCheck={false}
                className="h-8 text-sm"
                value={draft.model}
                onChange={(event) => edit({ model: event.target.value })}
                placeholder={defaultLlmConfig.model}
              />
            </Field>
            <Field label="Address" htmlFor="llm-base-url">
              <Input
                id="llm-base-url"
                inputMode="url"
                autoComplete="off"
                autoCapitalize="none"
                spellCheck={false}
                className="h-8 text-sm"
                value={draft.base_url}
                onChange={(event) => edit({ base_url: event.target.value })}
                placeholder={defaultLlmConfig.base_url}
              />
            </Field>
          </div>
          <Details>
            <div className="space-y-6 pb-2">
              <div className="grid gap-4 sm:grid-cols-2">
                <Field
                  label="API key variable"
                  htmlFor="llm-key-env"
                  hint="The name of the variable that holds the key, not the key. Leave it empty for Ollama or LM Studio."
                >
                  <Input
                    id="llm-key-env"
                    autoComplete="off"
                    autoCapitalize="none"
                    spellCheck={false}
                    className="h-8 font-mono text-sm"
                    value={draft.api_key_env}
                    onChange={(event) => edit({ api_key_env: event.target.value })}
                    placeholder="OPENAI_API_KEY"
                  />
                </Field>
                <Field
                  label="Context window"
                  htmlFor="llm-context"
                  hint="How much the model reads at once, in tokens."
                >
                  <Input
                    id="llm-context"
                    type="number"
                    min={1}
                    className="h-8 text-sm"
                    value={draft.context_window}
                    onChange={(event) => edit({ context_window: Number(event.target.value) })}
                  />
                </Field>
                <Field label="Give up after (seconds)" htmlFor="llm-timeout">
                  <Input
                    id="llm-timeout"
                    type="number"
                    min={1}
                    className="h-8 text-sm"
                    value={draft.request_timeout_secs}
                    onChange={(event) => edit({ request_timeout_secs: Number(event.target.value) })}
                  />
                </Field>
              </div>
              <div>
                <p className="type-body font-medium text-text-1">A different model for one job</p>
                <p className="type-meta mt-0.5 text-text-2">
                  Leave a field empty to use the model above.
                </p>
                <div className="divide-y divide-rule-soft">
                  {llmOverrideFeatures.map((feature) => (
                    <OverrideRow
                      key={feature.key}
                      label={feature.label}
                      override={draft.overrides?.[feature.key] ?? null}
                      onChange={(patch) =>
                        edit({ overrides: updateLlmOverride(draft, feature.key, patch).overrides })
                      }
                    />
                  ))}
                </div>
              </div>
              <LlmRoutesPanel features={currentStatus?.features} keys={currentStatus?.keys} />
            </div>
          </Details>
          <div className="mt-4 flex justify-start">
            <Button
              type="submit"
              size="sm"
              disabled={
                !isValid || save.isPending || configUnsupported || Object.keys(edits).length === 0
              }
            >
              Save model
            </Button>
          </div>
        </SettingGroup>
      </form>
    </div>
  );
}

const UPDATE_FIRST = "Update mxr on your computer, then restart it, to change these settings.";

function modelState(status: LlmStatus | undefined): string {
  if (!status) return "What writes the summaries and drafts.";
  if (!status.enabled) return "Not in use while summaries and writing help are off.";
  if (status.provider === "noop") return "Not set up yet. Enter a model and its address.";
  if (status.api_key_env && !status.api_key_present)
    return "The key for this model is missing. See Details.";
  return `In use now: ${status.model}.`;
}

function OverrideRow({
  label,
  override,
  onChange,
}: {
  label: string;
  override: LlmOverrideConfig | null;
  onChange: (patch: Partial<LlmOverrideConfig>) => void;
}) {
  return (
    <fieldset className="grid gap-2 py-3 sm:grid-cols-[8rem_1fr_1fr]">
      <legend className="type-meta mb-1.5 text-text-2">{label}</legend>
      <Select
        value={override?.enabled == null ? "inherit" : override.enabled ? "enabled" : "disabled"}
        onValueChange={(value) =>
          onChange({ enabled: value === "inherit" ? null : value === "enabled" })
        }
      >
        <SelectTrigger className="h-8 text-sm" aria-label={`${label}: on or off`}>
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          <SelectItem value="inherit">Same as above</SelectItem>
          <SelectItem value="enabled">On</SelectItem>
          <SelectItem value="disabled">Off</SelectItem>
        </SelectContent>
      </Select>
      <Input
        aria-label={`${label}: model name`}
        className="h-8 text-sm"
        value={override?.model ?? ""}
        onChange={(event) => onChange({ model: emptyToNull(event.target.value) })}
        placeholder="Model name"
      />
      <Input
        aria-label={`${label}: model address`}
        className="h-8 text-sm"
        value={override?.base_url ?? ""}
        onChange={(event) => onChange({ base_url: emptyToNull(event.target.value) })}
        placeholder="Address"
      />
    </fieldset>
  );
}

function llmConfigFromStatus(status: LlmStatus): LlmConfig {
  return {
    enabled: status.enabled,
    base_url: status.base_url ?? defaultLlmConfig.base_url,
    model:
      status.configured_model.trim() ||
      (status.model === "noop" ? "" : status.model.trim()) ||
      defaultLlmConfig.model,
    api_key_env: status.api_key_env ?? "",
    context_window:
      status.context_window > 0 ? status.context_window : defaultLlmConfig.context_window,
    request_timeout_secs:
      status.request_timeout_secs > 0
        ? status.request_timeout_secs
        : defaultLlmConfig.request_timeout_secs,
    allow_cloud_relationship_data: defaultLlmConfig.allow_cloud_relationship_data,
    overrides: emptyLlmOverrides(),
  };
}

function normalizeLlmConfig(config: LlmConfig): LlmConfig {
  return {
    ...config,
    models: config.models ?? [],
    overrides: config.overrides ?? emptyLlmOverrides(),
  };
}

function updateLlmOverride(
  config: LlmConfig,
  key: LlmOverrideKey,
  patch: Partial<LlmOverrideConfig>,
): LlmConfig {
  const current = config.overrides?.[key] ?? emptyLlmOverride();
  const next = pruneOverride({ ...current, ...patch });
  return {
    ...config,
    overrides: {
      ...emptyLlmOverrides(),
      ...config.overrides,
      [key]: next,
    },
  };
}

function emptyLlmOverride(): LlmOverrideConfig {
  return {
    enabled: null,
    base_url: null,
    model: null,
    api_key_env: null,
    context_window: null,
    request_timeout_secs: null,
  };
}

function emptyLlmOverrides(): components["schemas"]["LlmOverridesData"] {
  return {
    answer_coverage: null,
    archive_ask: null,
    asks: null,
    assistant: null,
    briefing: null,
    commitments: null,
    decision_log: null,
    delivery_extraction: null,
    draft_assist: null,
    draft_new: null,
    draft_refine: null,
    humanize_rewrite: null,
    relationship_summary: null,
    summarize: null,
  };
}

function pruneOverride(override: Partial<LlmOverrideConfig>): LlmOverrideConfig | null {
  const next: LlmOverrideConfig = {
    enabled: override.enabled ?? null,
    base_url: emptyToNull(override.base_url),
    model: emptyToNull(override.model),
    api_key_env: emptyToNull(override.api_key_env),
    context_window: override.context_window ?? null,
    request_timeout_secs: override.request_timeout_secs ?? null,
  };
  const hasValue = Object.values(next).some((value) => value !== null && value !== undefined);
  return hasValue ? next : null;
}

function emptyToNull(value?: string | null): string | null {
  const trimmed = value?.trim() ?? "";
  return trimmed.length > 0 ? trimmed : null;
}

function isNotFoundError(error: unknown): boolean {
  if (error instanceof Error && "status" in error && typeof error.status === "number")
    return error.status === 404;
  return error instanceof Error && /^404\b/.test(error.message);
}
