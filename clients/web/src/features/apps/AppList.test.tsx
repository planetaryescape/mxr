/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, test, vi } from "vitest";

import { SettingsApps, SetupApps } from "./AppList";
import type { CompanionApp } from "./api";

const api = vi.hoisted(() => ({
  fetchCompanionApps: vi.fn<() => Promise<{ apps: CompanionApp[] }>>(),
  installCompanionApp: vi.fn<(app: string) => Promise<{ apps: CompanionApp[] }>>(),
}));

vi.mock("./api", () => api);

const todos: CompanionApp = {
  id: "email_todos",
  name: "Email To-Dos",
  description: "Tasks from your email.",
  state: "not_installed",
  guide_url: "https://mxr.sh/guides/email-todos-app/",
};

const raycast: CompanionApp = {
  id: "raycast",
  name: "mxr for Raycast",
  description: "Email in Raycast.",
  state: "not_installed",
  guide_url: "https://mxr.sh/guides/raycast/",
  store_url: "https://www.raycast.com/bhekanik/mxr",
};

function show(children: ReactNode) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(<QueryClientProvider client={client}>{children}</QueryClientProvider>);
}

afterEach(() => vi.resetAllMocks());

describe("choosing apps", () => {
  test("nothing installs until the person chooses it", async () => {
    api.fetchCompanionApps.mockResolvedValue({ apps: [todos, raycast] });
    show(<SetupApps />);

    expect(await screen.findByText("Tasks from your email.")).toBeVisible();
    expect(screen.getByRole("link", { name: /open raycast store/i })).toHaveAttribute(
      "href",
      raycast.store_url,
    );
    expect(api.installCompanionApp).not.toHaveBeenCalled();
  });

  test("a chosen app is followed until it is installed", async () => {
    api.fetchCompanionApps
      .mockResolvedValueOnce({ apps: [todos] })
      .mockResolvedValue({ apps: [{ ...todos, state: "installed" }] });
    api.installCompanionApp.mockResolvedValue({ apps: [{ ...todos, state: "installing" }] });
    show(<SettingsApps />);

    fireEvent.click(await screen.findByRole("button", { name: /install: email to-dos/i }));

    expect(await screen.findByText("Installing…")).toBeVisible();
    expect(screen.getByRole("button", { name: /install: email to-dos/i })).toBeDisabled();
    expect(await screen.findByText("Installed", {}, { timeout: 3000 })).toBeVisible();
    expect(screen.queryByRole("button")).toBeNull();
    expect(api.installCompanionApp).toHaveBeenCalledExactlyOnceWith("email_todos");
  });

  test("a failed install says what to do and can be tried again", async () => {
    api.fetchCompanionApps.mockResolvedValue({
      apps: [{ ...todos, state: "failed", problem: "Check your internet connection." }],
    });
    show(<SettingsApps />);

    expect(await screen.findByText(/check your internet connection/i)).toBeVisible();
    expect(screen.getByRole("link", { name: /email to-dos guide/i })).toHaveAttribute(
      "href",
      todos.guide_url,
    );
    expect(screen.getByRole("button", { name: /try again: email to-dos/i })).toBeEnabled();
  });

  test("an install that cannot start says so", async () => {
    api.fetchCompanionApps.mockResolvedValue({ apps: [todos] });
    api.installCompanionApp.mockRejectedValue(new Error("offline"));
    show(<SettingsApps />);

    fireEvent.click(await screen.findByRole("button", { name: /install: email to-dos/i }));

    expect(await screen.findByText(/the install did not start/i)).toBeVisible();
  });

  test.each([
    ["no app fits", () => api.fetchCompanionApps.mockResolvedValue({ apps: [] }), /no other mxr/i],
    [
      "the check fails",
      () => api.fetchCompanionApps.mockRejectedValue(new Error("403")),
      /could not check/i,
    ],
  ])("when %s, Settings explains and setup leaves it out", async (_name, arrange, message) => {
    arrange();
    const setup = show(<SetupApps />);
    show(<SettingsApps />);

    expect(await screen.findByText(message)).toBeVisible();
    expect(setup.container).toBeEmptyDOMElement();
  });
});
