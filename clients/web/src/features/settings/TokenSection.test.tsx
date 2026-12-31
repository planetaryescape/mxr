import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { TokenSection } from "./TokenSection";

const fetchBridge = vi.fn<typeof fetch>();
let submit: ReturnType<typeof vi.spyOn>;

beforeEach(() => {
  window.history.replaceState({}, "", "/settings/token?reason=expired");
  vi.stubGlobal("fetch", fetchBridge);
  fetchBridge.mockReset();
  submit = vi.spyOn(HTMLFormElement.prototype, "submit").mockImplementation(() => {});
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function connect(token: string) {
  fireEvent.change(screen.getByLabelText("Access key"), { target: { value: token } });
  fireEvent.click(screen.getByRole("button", { name: /Save and (reload|connect)/ }));
}

test("checks the pasted token before storing it and opens mail without the expired URL", async () => {
  fetchBridge.mockResolvedValue(Response.json({}, { status: 200 }));
  render(<TokenSection />);
  connect("  valid-token  ");

  await waitFor(() => expect(submit).toHaveBeenCalledOnce());
  const [url, init] = fetchBridge.mock.calls[0] ?? [];
  expect(url).toBe(`${window.location.origin}/api/v1/admin/status`);
  expect(new Headers(init?.headers).get("authorization")).toBe("Bearer valid-token");
  expect(window.localStorage.getItem("mxr.bridgeToken")).toBe("valid-token");
  const form = submit.mock.instances[0] as HTMLFormElement;
  expect(new URL(form.action).pathname).toBe("/now");
  expect(new URL(form.action).search).toBe("");
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
});

test("a rejected token stays on the form and does not replace the stored token", async () => {
  window.localStorage.setItem("mxr.bridgeToken", "existing-token");
  fetchBridge.mockResolvedValue(Response.json({}, { status: 401 }));
  render(<TokenSection />);
  connect("wrong-token");

  await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent(/key/i));
  await waitFor(() =>
    expect(screen.getByRole("button", { name: /Save and (reload|connect)/ })).toBeEnabled(),
  );
  expect(window.localStorage.getItem("mxr.bridgeToken")).toBe("existing-token");
  expect(submit).not.toHaveBeenCalled();
});

test("says a browser without a key has none, and gives the command that prints it", async () => {
  const writeText = vi.fn<Clipboard["writeText"]>().mockResolvedValue();
  vi.stubGlobal("navigator", { clipboard: { writeText } });
  render(<TokenSection />);

  expect(screen.getByRole("alert")).toHaveTextContent("This browser has no access key yet.");
  expect(screen.getByText("mxr web key")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "Copy command" }));
  await waitFor(() => expect(writeText).toHaveBeenCalledWith("mxr web key"));
});

test("says a saved key was not accepted", () => {
  window.localStorage.setItem("mxr.bridgeToken", "old-token");
  render(<TokenSection />);

  expect(screen.getByRole("alert")).toHaveTextContent("mxr did not accept the access key");
  expect(screen.getByText("mxr web key")).toBeVisible();
});
