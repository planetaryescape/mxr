import { Link } from "@tanstack/react-router";
import { Moon, Palette, Sun } from "lucide-react";

import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useUiPrefs, type Theme } from "@/state/uiPrefsStore";

const themes: { id: Theme; label: string; description: string }[] = [
  { id: "midnight", label: "Dark", description: "The usual dark theme" },
  { id: "eclipse", label: "Soft dark", description: "Less glare, for late nights" },
  { id: "paper", label: "Warm light", description: "Easy on the eyes by day" },
  { id: "light", label: "Light", description: "The usual light theme" },
  { id: "system", label: "Match my device", description: "Light or dark, as your device is set" },
];

export function ThemePicker() {
  const theme = useUiPrefs((s) => s.theme);
  const setTheme = useUiPrefs((s) => s.setTheme);
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button variant="ghost" size="icon" aria-label="Theme">
          {theme === "light" || theme === "paper" ? (
            <Sun className="size-3.5" />
          ) : (
            <Moon className="size-3.5" />
          )}
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" className="w-64">
        <DropdownMenuLabel>Theme</DropdownMenuLabel>
        <DropdownMenuSeparator />
        <DropdownMenuRadioGroup value={theme} onValueChange={(v) => setTheme(v as Theme)}>
          {themes.map((t) => (
            <DropdownMenuRadioItem
              key={t.id}
              value={t.id}
              className="flex flex-col items-start py-2"
            >
              <span className="type-body font-medium">{t.label}</span>
              <span className="type-meta text-text-2">{t.description}</span>
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
        <DropdownMenuSeparator />
        <DropdownMenuItem asChild>
          <Link to="/settings/$section" params={{ section: "theme" }}>
            <Palette className="size-4" /> Appearance settings
          </Link>
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
