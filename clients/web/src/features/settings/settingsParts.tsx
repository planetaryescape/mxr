import { Trash2 } from "lucide-react";
import { createContext, useContext, useEffect, useRef, type ReactNode } from "react";

import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { cn } from "@/lib/utils";

import { settingAnchor } from "./settingsIndex";

const RULE = "border-b border-rule-soft";

interface SettingsPane {
  heading: "h2" | "h3";
  landing: { anchor: string; visit: string } | null;
}

const PaneContext = createContext<SettingsPane>({ heading: "h3", landing: null });

export const SettingsPaneProvider = PaneContext.Provider;

const FIRST_CONTROL =
  'input:not([type="hidden"]):not(:disabled), select:not(:disabled), textarea:not(:disabled), button:not(:disabled), a[href]';

function useLandingRef<T extends HTMLElement>(label: string) {
  const { landing } = useContext(PaneContext);
  const ref = useRef<T>(null);
  const visit = landing?.anchor === settingAnchor(label) ? landing.visit : null;
  useEffect(() => {
    const node = ref.current;
    if (visit === null || !node) return;
    node.closest("details")?.setAttribute("open", "");
    node.scrollIntoView({ block: "center" });
    (node.querySelector<HTMLElement>(FIRST_CONTROL) ?? node).focus({ preventScroll: true });
  }, [visit]);
  return { ref, visit };
}

function Landed({ visit }: { visit: string | null }) {
  return visit === null ? null : (
    <span key={visit} aria-hidden className="landed pointer-events-none absolute inset-0" />
  );
}

export function SettingRow({
  label,
  description,
  htmlFor,
  children,
}: {
  label: string;
  description?: ReactNode;
  htmlFor?: string;
  children?: ReactNode;
}) {
  const { ref, visit } = useLandingRef<HTMLDivElement>(label);
  return (
    <div
      ref={ref}
      tabIndex={-1}
      className={cn(
        "relative flex flex-wrap items-center justify-between gap-x-6 gap-y-2 py-3 outline-none",
        RULE,
      )}
    >
      <Landed visit={visit} />
      <div className="min-w-0 flex-1 basis-52">
        {htmlFor ? (
          <label htmlFor={htmlFor} className="type-body block font-medium text-text-1">
            {label}
          </label>
        ) : (
          <div className="type-body font-medium text-text-1">{label}</div>
        )}
        {description ? (
          <p className="type-meta mt-0.5 max-w-[60ch] text-text-2">{description}</p>
        ) : null}
      </div>
      {children ? <div className="max-w-full shrink-0">{children}</div> : null}
    </div>
  );
}

export function SettingGroup({
  label,
  description,
  actions,
  children,
}: {
  label: string;
  description?: ReactNode;
  actions?: ReactNode;
  children?: ReactNode;
}) {
  const { ref, visit } = useLandingRef<HTMLElement>(label);
  const { heading: Heading } = useContext(PaneContext);
  return (
    <section ref={ref} tabIndex={-1} className="mt-8 outline-none first:mt-0">
      <div
        className={cn(
          "relative flex flex-wrap items-end justify-between gap-x-6 gap-y-2 pb-2",
          RULE,
        )}
      >
        <Landed visit={visit} />
        <div className="min-w-0 flex-1 basis-52">
          <Heading className="type-body font-semibold text-text-1">{label}</Heading>
          {description ? (
            <p className="type-meta mt-0.5 max-w-[60ch] text-text-2">{description}</p>
          ) : null}
        </div>
        {actions}
      </div>
      {children}
    </section>
  );
}

export function SettingItems({ label, children }: { label: string; children: ReactNode }) {
  return (
    <ul aria-label={label} className="divide-y divide-rule-soft">
      {children}
    </ul>
  );
}

export function SettingItem({
  title,
  meta,
  actions,
}: {
  title: ReactNode;
  meta?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <li className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 py-2.5">
      <div className="min-w-0 flex-1 basis-40">
        <div className="type-body break-words text-text-1">{title}</div>
        {meta ? <div className="type-meta mt-0.5 break-words text-text-2">{meta}</div> : null}
      </div>
      {actions ? <div className="flex shrink-0 flex-wrap items-center gap-2">{actions}</div> : null}
    </li>
  );
}

export function SettingNote({ children, className }: { children: ReactNode; className?: string }) {
  return <p className={cn("type-body max-w-[65ch] text-text-2", className)}>{children}</p>;
}

export function SelectSetting<T extends string>({
  label,
  description,
  value,
  options,
  onChange,
}: {
  label: string;
  description?: ReactNode;
  value: T;
  options: { value: T; label: string }[];
  onChange: (value: T) => void;
}) {
  return (
    <SettingRow label={label} description={description}>
      <Select value={value} onValueChange={(next) => onChange(next as T)}>
        <SelectTrigger className="h-8 w-52 text-sm" aria-label={label}>
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {options.map((option) => (
            <SelectItem key={option.value} value={option.value} className="text-sm">
              {option.label}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </SettingRow>
  );
}

export function ToggleSetting({
  id,
  label,
  description,
  checked,
  disabled,
  onChange,
}: {
  id: string;
  label: string;
  description?: ReactNode;
  checked: boolean;
  disabled?: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <SettingRow label={label} description={description} htmlFor={id}>
      <Switch id={id} checked={checked} disabled={disabled} onCheckedChange={onChange} />
    </SettingRow>
  );
}

export function Field({
  label,
  htmlFor,
  hint,
  children,
}: {
  label: string;
  htmlFor?: string;
  hint?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="space-y-1.5">
      <label htmlFor={htmlFor} className="type-body block font-medium text-text-1">
        {label}
      </label>
      {children}
      {hint ? <p className="type-meta text-text-2">{hint}</p> : null}
    </div>
  );
}

export function ConfirmDelete({
  what,
  description,
  disabled,
  onConfirm,
}: {
  what: string;
  description: string;
  disabled?: boolean;
  onConfirm: () => void;
}) {
  return (
    <AlertDialog>
      <AlertDialogTrigger asChild>
        <Button variant="ghost" size="icon-sm" disabled={disabled} aria-label={`Delete ${what}`}>
          <Trash2 className="size-3.5" />
        </Button>
      </AlertDialogTrigger>
      <AlertDialogContent yesNo>
        <AlertDialogHeader>
          <AlertDialogTitle>Delete {what}?</AlertDialogTitle>
          <AlertDialogDescription>{description}</AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>Cancel</AlertDialogCancel>
          <AlertDialogAction variant="destructive" onClick={onConfirm}>
            Delete
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
