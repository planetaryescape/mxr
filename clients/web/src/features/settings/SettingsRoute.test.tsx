/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { LlmSettingsSection } from "./LlmSettingsSection";

const api = vi.hoisted(() => ({
  fetch: vi.fn<(path: string, opts?: unknown) => Promise<unknown>>(),
}));

const accountsApi = vi.hoisted(() => ({
  fetchAccounts: vi.fn<() => Promise<unknown>>(),
  setDefaultAccount: vi.fn<(key: string) => Promise<unknown>>(),
}));

vi.mock("@/api/client", async () => (await import("@/test/bridge")).mockBridge(api.fetch));

vi.mock("@/features/accounts/api", () => ({
  fetchAccounts: accountsApi.fetchAccounts,
  setDefaultAccount: accountsApi.setDefaultAccount,
}));

vi.mock("sonner", () => ({
  toast: {
    success: vi.fn<(message: string) => void>(),
    error: vi.fn<(message: string) => void>(),
  },
}));

function renderWithQueryClient(children: ReactNode) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  return render(<QueryClientProvider client={queryClient}>{children}</QueryClientProvider>);
}

describe("LlmSettingsSection", () => {
  beforeEach(() => {
    api.fetch.mockImplementation((path, opts) => {
      if (path === "/api/v1/platform/llm/config" && !opts) {
        return Promise.resolve({
          config: {
            enabled: false,
            base_url: "http://localhost:11434/v1",
            model: "qwen2.5:3b-instruct",
            api_key_env: "",
            context_window: 8192,
            request_timeout_secs: 120,
            allow_cloud_relationship_data: false,
          },
        });
      }
      if (path === "/api/v1/platform/llm/status") {
        return Promise.resolve({
          status: {
            enabled: false,
            provider: "noop",
            model: "noop",
            configured_model: "qwen2.5:3b-instruct",
            base_url: null,
            api_key_env: null,
            api_key_present: false,
            context_window: 0,
            supports_streaming: false,
            request_timeout_secs: 120,
          },
        });
      }
      if (path === "/api/v1/platform/llm/config" && opts) {
        return Promise.resolve({
          config: {
            enabled: true,
            base_url: "https://api.openai.com/v1",
            model: "gpt-5-mini",
            api_key_env: "OPENAI_API_KEY",
            context_window: 16384,
            request_timeout_secs: 45,
            allow_cloud_relationship_data: true,
          },
        });
      }
      throw new Error(`unexpected request: ${path}`);
    });
  });

  afterEach(() => {
    vi.clearAllMocks();
  });

  const configPosts = () =>
    api.fetch.mock.calls
      .filter(([path, opts]) => path === "/api/v1/platform/llm/config" && opts)
      .map(([, opts]) => (opts as { body: Record<string, unknown> }).body);

  test("a switch saves at once and leaves an unsaved model alone", async () => {
    renderWithQueryClient(<LlmSettingsSection />);
    fireEvent.change(await screen.findByLabelText("Name"), { target: { value: "gpt-5-mini" } });

    fireEvent.click(screen.getByRole("switch", { name: "Summaries and writing help" }));

    await waitFor(() => expect(configPosts()).toHaveLength(1));
    expect(configPosts()[0]).toMatchObject({ enabled: true, model: "qwen2.5:3b-instruct" });
    expect(screen.getByLabelText("Name")).toHaveValue("gpt-5-mini");
  });

  test("saves the model with the name of the key variable, never a key", async () => {
    renderWithQueryClient(<LlmSettingsSection />);
    const fill = (label: string, value: string) =>
      fireEvent.change(screen.getByLabelText(label), { target: { value } });

    await screen.findByLabelText("Name");
    fill("Name", "gpt-5-mini");
    fill("Address", "https://api.openai.com/v1");
    fill("API key variable", "OPENAI_API_KEY");
    fill("Context window", "16384");
    fill("Give up after (seconds)", "45");
    fireEvent.click(screen.getByRole("button", { name: "Save model" }));

    await waitFor(() => expect(configPosts()).toHaveLength(1));
    expect(configPosts()[0]).toMatchObject({
      base_url: "https://api.openai.com/v1",
      model: "gpt-5-mini",
      api_key_env: "OPENAI_API_KEY",
      context_window: 16384,
      request_timeout_secs: 45,
    });
    expect(screen.queryByLabelText(/^api key$/i)).not.toBeInTheDocument();
  });
});
