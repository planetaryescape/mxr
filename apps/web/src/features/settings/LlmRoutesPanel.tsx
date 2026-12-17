import { ArrowRight } from "lucide-react";

import type { components } from "@/api/generated";
import { Badge } from "@/components/ui/badge";

export type LlmFeatureStatus = components["schemas"]["LlmFeatureStatusData"];
export type LlmKeyStatus = components["schemas"]["LlmKeyStatusData"];
type LlmRouteStatus = components["schemas"]["LlmRouteStatusData"];
type LlmEndpointStatus = components["schemas"]["LlmEndpointStatusData"];

type BadgeVariant = "success" | "warning" | "destructive" | "secondary" | "outline";

const routeVariants = {
  ok: "success",
  cooling: "warning",
  broken: "destructive",
  recovering: "outline",
  probing: "outline",
  no_key: "secondary",
} as const satisfies Record<LlmRouteStatus["state"], BadgeVariant>;

export function LlmRoutesPanel({
  features,
  keys,
}: {
  features: LlmFeatureStatus[] | undefined;
  keys: LlmKeyStatus[] | undefined;
}) {
  const rows = features ?? [];
  const anyRouted = rows.some((feature) => feature.routed || (feature.fallback?.length ?? 0) > 0);
  if (rows.length === 0) return null;

  return (
    <section className="space-y-3" aria-label="Models and routes">
      <div>
        <h3 className="text-sm font-semibold">Models and routes</h3>
        <p className="mt-1 max-w-2xl text-2xs text-muted-foreground">
          What each feature uses right now. A Claude model goes to Anthropic first and a GPT model
          to OpenAI first, each then to OpenRouter when it is not working; mxr remembers which one
          is failing and tries it again later. The assistant's model is also picked under its
          message box.
        </p>
      </div>
      <ul className="divide-y divide-border/60 border-y border-border/60">
        {rows.map((feature) => (
          <li
            key={feature.feature}
            className="grid gap-1 py-2 lg:grid-cols-[180px_200px_1fr] lg:items-center"
          >
            <span className="text-xs font-medium">{featureLabel(feature.feature)}</span>
            <span className="font-mono text-2xs text-muted-foreground">{feature.model}</span>
            <FeatureRoutes feature={feature} />
          </li>
        ))}
      </ul>
      {anyRouted || keys?.some((key) => key.present) ? <KeyList keys={keys ?? []} /> : null}
      <p className="text-2xs text-muted-foreground">
        Keys are stored with the command line, not here:{" "}
        <code className="font-mono">printf %s &quot;$KEY&quot; | mxr llm key set anthropic</code>{" "}
        (or <code className="font-mono">openai</code> or{" "}
        <code className="font-mono">openrouter</code>).
      </p>
    </section>
  );
}

function endpointBadgeLabel(endpoint: LlmEndpointStatus, includeModel: boolean): string {
  const base = endpoint.base_url || "mail host";
  const target = includeModel
    ? endpoint.base_url
      ? `${endpoint.base_url} (${endpoint.model})`
      : endpoint.model
    : base;
  return `${target}: ${stateLabel(endpoint.state, endpoint.reason, endpoint.retry_at)}${endpoint.next ? " (in use)" : ""}`;
}

function FeatureRoutes({ feature }: { feature: LlmFeatureStatus }) {
  if (!feature.enabled) {
    return <span className="text-2xs text-muted-foreground">Off</span>;
  }
  const blocked = feature.blocked ? (
    <span className="text-2xs text-warning">Blocked: {feature.blocked}</span>
  ) : null;
  const fallbackEndpoints = feature.fallback_endpoints ?? [];
  if (feature.endpoint) {
    const fallbackRoutes = feature.fallback ?? [];
    return (
      <div className="flex flex-wrap items-center gap-2">
        <Badge variant={routeVariants[feature.endpoint.state] ?? "outline"}>
          {endpointBadgeLabel(feature.endpoint, false)}
        </Badge>
        {fallbackRoutes.map((route) => (
          <span key={route.provider} className="flex items-center gap-2">
            <ArrowRight aria-hidden className="size-3 text-muted-foreground" />
            <Badge variant={routeVariants[route.state] ?? "outline"}>
              {providerName(route.provider)}: {routeLabel(route)}
              {route.next ? " (in use)" : ""}
            </Badge>
          </span>
        ))}
        {fallbackEndpoints.map((endpoint) => (
          <span key={`${endpoint.base_url}:${endpoint.model}`} className="flex items-center gap-2">
            <ArrowRight aria-hidden className="size-3 text-muted-foreground" />
            <Badge variant={routeVariants[endpoint.state] ?? "outline"}>
              {endpointBadgeLabel(endpoint, true)}
            </Badge>
          </span>
        ))}
        {feature.fallback_withheld ? (
          <span className="text-2xs text-muted-foreground">{feature.fallback_withheld}</span>
        ) : null}
        {blocked}
      </div>
    );
  }
  if (!feature.routed) {
    return (
      <div className="flex flex-wrap items-center gap-2">
        <span className="font-mono text-2xs text-muted-foreground">
          {feature.base_url ?? "mail host"}
        </span>
        <Badge variant="outline">{feature.cloud ? "cloud" : "local"}</Badge>
        {blocked}
      </div>
    );
  }
  return (
    <div className="flex flex-wrap items-center gap-2">
      {(feature.routes ?? []).map((route, index) => (
        <span key={route.provider} className="flex items-center gap-2">
          {index > 0 ? <ArrowRight aria-hidden className="size-3 text-muted-foreground" /> : null}
          <Badge variant={routeVariants[route.state] ?? "outline"}>
            {providerName(route.provider)}: {routeLabel(route)}
            {route.next ? " (in use)" : ""}
          </Badge>
        </span>
      ))}
      {fallbackEndpoints.map((endpoint) => (
        <span key={`${endpoint.base_url}:${endpoint.model}`} className="flex items-center gap-2">
          <ArrowRight aria-hidden className="size-3 text-muted-foreground" />
          <Badge variant={routeVariants[endpoint.state] ?? "outline"}>
            {endpointBadgeLabel(endpoint, true)}
          </Badge>
        </span>
      ))}
      {blocked}
    </div>
  );
}

function KeyList({ keys }: { keys: LlmKeyStatus[] }) {
  return (
    <ul className="space-y-1 text-2xs text-muted-foreground" aria-label="Provider keys">
      {keys.map((key) => (
        <li key={key.provider}>
          <span className="font-medium text-foreground">{providerName(key.provider)}</span>
          {": "}
          {key.present
            ? key.source === "stored"
              ? "key stored"
              : `key from ${key.env_var}`
            : `no key (set ${key.env_var} or store one)`}
        </li>
      ))}
    </ul>
  );
}

function routeLabel(route: LlmRouteStatus): string {
  return stateLabel(route.state, route.reason, route.retry_at);
}

function stateLabel(
  state: LlmRouteStatus["state"],
  reasonText: string | null | undefined,
  retryAt: string | null | undefined,
): string {
  const reason = reasonText ? ` (${reasonText})` : "";
  switch (state) {
    case "ok":
      return "ok";
    case "no_key":
      return "no key";
    case "cooling":
      return `cooling until ${clockTime(retryAt)}${reason}`;
    case "broken":
      return `broken: ${reasonText ?? "needs attention"}`;
    case "recovering":
      return `retry due${reason}`;
    case "probing":
      return `being retried${reason}`;
    default:
      return String(state);
  }
}

function clockTime(value: string | null | undefined): string {
  if (!value) return "soon";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return "soon";
  return date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

function providerName(provider: string): string {
  switch (provider) {
    case "openrouter":
      return "OpenRouter";
    case "openai":
      return "OpenAI";
    case "anthropic":
      return "Anthropic";
    default:
      return provider;
  }
}

function featureLabel(key: string): string {
  const words = key.replaceAll("_", " ");
  return words.charAt(0).toUpperCase() + words.slice(1);
}
