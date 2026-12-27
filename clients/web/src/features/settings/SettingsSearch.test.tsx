/* @vitest-environment jsdom */

import { fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { expect, test, vi } from "vitest";

import { findSettings, type SettingMatch } from "./settingsIndex";
import { SettingsSearch } from "./SettingsSearch";

const SECTIONS = [
  { id: "sound", label: "Sound", description: "What you hear." },
  { id: "voice", label: "Voice", description: "How your drafts sound." },
];

function Search({ onOpen }: { onOpen: (match: SettingMatch) => void }) {
  const [query, setQuery] = useState("");
  return (
    <SettingsSearch
      query={query}
      matches={findSettings(query, SECTIONS)}
      onQuery={setQuery}
      onOpen={onOpen}
    />
  );
}

function searchFor(query: string) {
  const field = screen.getByRole<HTMLInputElement>("searchbox", { name: "Find a setting" });
  fireEvent.change(field, { target: { value: query } });
  field.form?.requestSubmit();
}

test("Enter opens the first match", () => {
  const onOpen = vi.fn<(match: SettingMatch) => void>();
  render(<Search onOpen={onOpen} />);
  searchFor("voice");
  expect(onOpen).toHaveBeenCalledTimes(1);
  expect(onOpen.mock.calls[0]?.[0].section).toBe("voice");
});

test("Enter opens nothing when no setting matches", () => {
  const onOpen = vi.fn<(match: SettingMatch) => void>();
  render(<Search onOpen={onOpen} />);
  searchFor("zzzq");
  expect(onOpen).not.toHaveBeenCalled();
});
