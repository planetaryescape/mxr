import { KeyChip } from "@/components/KeyChip";
import { desktopApp } from "@/features/desktop/desktopApp";
import { isMacPlatform } from "@/lib/keys/chord";
import { SelectSetting, SettingRow } from "./settingsParts";
import {
  useUiPrefs,
  type Density,
  type ContrastPref,
  type HomeView,
  type MotionPref,
  type Theme,
} from "@/state/uiPrefsStore";

const HOMES: { value: HomeView; label: string }[] = [
  { value: "now", label: "Now" },
  { value: "inbox", label: "Inbox" },
];

const THEMES: { value: Theme; label: string }[] = [
  { value: "system", label: "Match my device" },
  { value: "midnight", label: "Dark" },
  { value: "eclipse", label: "Soft dark" },
  { value: "light", label: "Light" },
  { value: "paper", label: "Warm light" },
];

const DENSITIES: { value: Density; label: string }[] = [
  { value: "compact", label: "Compact" },
  { value: "regular", label: "Regular" },
  { value: "comfortable", label: "Comfortable" },
];

const MOTION: { value: MotionPref; label: string }[] = [
  { value: "system", label: "Match my device" },
  { value: "reduced", label: "Reduced" },
  { value: "full", label: "Full" },
];

const CONTRAST: { value: ContrastPref; label: string }[] = [
  { value: "system", label: "Match my device" },
  { value: "standard", label: "Normal" },
  { value: "increased", label: "Increased" },
];

export function AppearanceSection() {
  const theme = useUiPrefs((state) => state.theme);
  const setTheme = useUiPrefs((state) => state.setTheme);
  const density = useUiPrefs((state) => state.density);
  const setDensity = useUiPrefs((state) => state.setDensity);
  const motion = useUiPrefs((state) => state.motion);
  const setMotion = useUiPrefs((state) => state.setMotion);
  const contrast = useUiPrefs((state) => state.contrast);
  const setContrast = useUiPrefs((state) => state.setContrast);
  const home = useUiPrefs((state) => state.home);
  const setHome = useUiPrefs((state) => state.setHome);
  return (
    <div>
      <SelectSetting
        label="Home"
        description="Now shows the few things that need you. Inbox shows everything, newest first."
        value={home}
        options={HOMES}
        onChange={setHome}
      />
      <SelectSetting
        label="Theme"
        description="Match my device turns dark when your device does."
        value={theme}
        options={THEMES}
        onChange={setTheme}
      />
      <SelectSetting
        label="Row height"
        description="How much fits on screen in your lists."
        value={density}
        options={DENSITIES}
        onChange={setDensity}
      />
      <SettingRow
        label="Text size"
        description={
          desktopApp()
            ? "Zoom In and Zoom Out in the View menu change text, icons and rows together."
            : "Your browser's zoom changes text, icons and rows together."
        }
      >
        <span className="flex gap-1">
          {["+", "−", "0"].map((key) => (
            <KeyChip key={key}>{isMacPlatform() ? `⌘${key}` : `Ctrl ${key}`}</KeyChip>
          ))}
        </span>
      </SettingRow>
      <SelectSetting
        label="Motion"
        description="Reduced keeps fades and removes movement."
        value={motion}
        options={MOTION}
        onChange={setMotion}
      />
      <SelectSetting
        label="Contrast"
        description="Increased makes text and borders stronger."
        value={contrast}
        options={CONTRAST}
        onChange={setContrast}
      />
    </div>
  );
}
