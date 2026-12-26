/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { components } from "@/api/generated";
import { reregisterCatalog } from "@/lib/actions/catalog";
import { setServedKeys } from "@/lib/actions/definition";
import { useKeymapStore } from "@/state/keymapStore";

import type { KeysChange, KeysUpdate } from "./keysApi";

const updateKeys = vi.fn<(change: KeysChange, dryRun: boolean) => Promise<KeysUpdate>>();
vi.mock("./keysApi", () => ({
  updateKeys: (change: KeysChange, dryRun: boolean) => updateKeys(change, dryRun),
}));

const { KeybindingsSection } = await import("./KeybindingsSection");

type Served = components["schemas"]["KeymapData"];

function served(overrides: Partial<Served> = {}): Served {
  return { actions: [], single_keys: true, remapped: [], problems: [], ...overrides } as Served;
}

function answer(update: Partial<KeysUpdate>): KeysUpdate {
  return { saved: false, file: "/c/keys.toml", problems: [], keymap: served(), ...update };
}

function editArchive() {
  fireEvent.click(screen.getAllByLabelText("Change keys for Archive")[0]!);
  const input = screen.getByLabelText(/Keys for Archive/);
  const form = within(input.closest("form")!);
  return { input, save: form.getByText("Save").closest("button")!, form };
}

function renderSection() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <KeybindingsSection />
    </QueryClientProvider>,
  );
}

afterEach(() => {
  updateKeys.mockReset();
  setServedKeys(null);
  reregisterCatalog();
  useKeymapStore.setState({ singleKeys: true, remapped: [], problems: [] });
});

describe("KeybindingsSection", () => {
  it("names a conflict and keeps Save off", async () => {
    updateKeys.mockResolvedValue(
      answer({
        problems: [
          "[actions] mail.archive: web scope `list`: `s` is bound to mail.archive, mail.star",
          "[actions] mail.archive: TUI context `list`: `s` is bound to mail.archive, mail.star",
        ],
      }),
    );
    renderSection();
    const { input, save, form } = editArchive();
    fireEvent.change(input, { target: { value: "s" } });
    expect(await form.findByText("s is already used by Star or unstar.")).toBeVisible();
    expect(save).toBeDisabled();
    expect(updateKeys).not.toHaveBeenCalledWith(expect.anything(), false);
  });

  it("saves both shortcuts of one row together", async () => {
    updateKeys.mockResolvedValue(answer({ saved: true }));
    renderSection();
    fireEvent.click(screen.getAllByLabelText("Change keys for Undo last action")[0]!);
    const [first, second] = screen.getAllByLabelText(/eys for Undo last action/, {
      selector: "input",
    });
    expect(first).toHaveFocus();
    fireEvent.change(first!, { target: { value: "u, y" } });
    fireEvent.change(second!, { target: { value: "Mod+Shift+u" } });
    const save = within(first!.closest("form")!).getByText("Save").closest("button")!;
    await waitFor(() => expect(save).toBeEnabled());
    fireEvent.click(save);
    await waitFor(() => expect(first).not.toBeInTheDocument());
    expect(second).not.toBeInTheDocument();
    expect(updateKeys.mock.calls.filter(([, dryRun]) => !dryRun)).toEqual([
      [{ kind: "set_action", id: "mail.undo", keys: ["u", "y"] }, false],
      [{ kind: "set_action", id: "mail.undo-chord", keys: ["Mod+Shift+u"] }, false],
    ]);
  });
});
