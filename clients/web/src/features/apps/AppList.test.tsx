/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, test, vi } from "vitest";

import { SettingsApps, SetupApps } from "./AppList";
import type { CompanionApp } from "./api";

type Listed = { computer: string; apps: CompanionApp[] };

const computer = "studio";

const api = vi.hoisted(() => ({
  fetchCompanionApps: vi.fn<() => Promise<Listed>>(),
  installCompanionApp: vi.fn<(app: string) => Promise<Listed>>(),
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
    api.fetchCompanionApps.mockResolvedValue({ computer, apps: [todos, raycast] });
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
      .mockResolvedValueOnce({ computer, apps: [todos] })
      .mockResolvedValue({ computer, apps: [{ ...todos, state: "installed" }] });
    api.installCompanionApp.mockResolvedValue({
      computer,
      apps: [{ ...todos, state: "installing" }],
    });
    show(<SettingsApps />);

    fireEvent.click(await screen.findByRole("button", { name: /install: email to-dos/i }));

    expect(await screen.findByText("Installing…")).toBeVisible();
    expect(screen.getByRole("button", { name: /install: email to-dos/i })).toBeDisabled();
    expect(await screen.findByText("Installed", {}, { timeout: 3000 })).toBeVisible();
    expect(screen.queryByRole("button")).toBeNull();
    expect(api.installCompanionApp).toHaveBeenCalledExactlyOnceWith("email_todos");
  });

  test.each([
    ["setup", <SetupApps key="setup" />],
    ["Settings", <SettingsApps key="settings" />],
  ])("%s names the computer that gets the app", async (_place, list) => {
    api.fetchCompanionApps.mockResolvedValue({ computer, apps: [todos] });
    show(list);

    expect(await screen.findByText("studio")).toBeVisible();
  });

  test("a failed install says what to do and can be tried again", async () => {
    api.fetchCompanionApps.mockResolvedValue({
      computer,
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
    api.fetchCompanionApps.mockResolvedValue({ computer, apps: [todos] });
    api.installCompanionApp.mockRejectedValue(new Error("offline"));
    show(<SettingsApps />);

    fireEvent.click(await screen.findByRole("button", { name: /install: email to-dos/i }));

    expect(await screen.findByText(/the install did not start/i)).toBeVisible();
  });

  test("an app that did install after a lost answer shows no error", async () => {
    api.fetchCompanionApps.mockResolvedValueOnce({ computer, apps: [todos] });
    api.installCompanionApp.mockRejectedValue(new Error("offline"));
    show(<SettingsApps />);
    fireEvent.click(await screen.findByRole("button", { name: /install: email to-dos/i }));
    expect(await screen.findByText(/the install did not start/i)).toBeVisible();

    api.fetchCompanionApps.mockResolvedValue({
      computer,
      apps: [{ ...todos, state: "installed" }],
    });
    window.dispatchEvent(new Event("visibilitychange"));

    expect(await screen.findByText("Installed")).toBeVisible();
    expect(screen.queryByText(/the install did not start/i)).toBeNull();
  });

  test("a slow older list does not hide an install that started", async () => {
    api.fetchCompanionApps
      .mockResolvedValueOnce({ computer, apps: [todos] })
      .mockImplementationOnce(
        () => new Promise((resolve) => setTimeout(resolve, 300, { computer, apps: [todos] })),
      )
      .mockResolvedValue({ computer, apps: [{ ...todos, state: "installing" }] });
    api.installCompanionApp.mockResolvedValue({
      computer,
      apps: [{ ...todos, state: "installing" }],
    });
    show(<SettingsApps />);
    const button = await screen.findByRole("button", { name: /install: email to-dos/i });
    window.dispatchEvent(new Event("visibilitychange"));
    await waitFor(() => expect(api.fetchCompanionApps).toHaveBeenCalledTimes(2));

    fireEvent.click(button);
    expect(await screen.findByText("Installing…")).toBeVisible();

    await waitFor(() => expect(api.fetchCompanionApps).toHaveBeenCalledTimes(3), {
      timeout: 3000,
    });
    expect(screen.getByText("Installing…")).toBeVisible();
  });

  test.each([
    [
      "no app fits",
      () => api.fetchCompanionApps.mockResolvedValue({ computer, apps: [] }),
      /no other mxr/i,
    ],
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
    expect(screen.queryByRole("button", { name: /install/i })).toBeNull();
    expect(setup.container).toBeEmptyDOMElement();
  });
});
