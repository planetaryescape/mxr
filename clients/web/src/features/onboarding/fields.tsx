import { useId, type ReactNode } from "react";

import { Input, type InputProps } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { explainConnectionError } from "@/features/accounts/connectionErrors";

export function Text({
  label,
  hint,
  onChange,
  ...input
}: Omit<InputProps, "onChange" | "id" | "value"> & {
  label: string;
  value: string;
  onChange?: (value: string) => void;
  hint?: string;
}) {
  const id = useId();
  const hintId = `${id}-hint`;
  return (
    <div className="space-y-1">
      <Label htmlFor={id}>{label}</Label>
      <Input
        id={id}
        type="text"
        autoCapitalize="none"
        autoCorrect="off"
        spellCheck={false}
        {...input}
        aria-describedby={hint ? hintId : undefined}
        onChange={(event) => onChange?.(event.target.value)}
      />
      {hint ? (
        <p id={hintId} className="text-2xs text-muted-foreground">
          {hint}
        </p>
      ) : null}
    </div>
  );
}

export function NumberField({
  label,
  value,
  onChange,
}: {
  label: string;
  value: number;
  onChange: (value: number) => void;
}) {
  const id = useId();
  return (
    <div className="space-y-1">
      <Label htmlFor={id}>{label}</Label>
      <Input
        id={id}
        type="number"
        inputMode="numeric"
        value={value}
        onChange={(event) => onChange(Number(event.target.value))}
      />
    </div>
  );
}

export function ExternalLink({ href, children }: { href: string; children: ReactNode }) {
  return (
    <a
      href={href}
      target="_blank"
      rel="noopener noreferrer"
      className="underline hover:text-foreground"
    >
      {children}
    </a>
  );
}

export function ConnectionError({ raw }: { raw: string }) {
  return (
    <div
      role="alert"
      className="mt-4 max-w-md rounded-md border border-destructive/40 px-3 py-2.5 text-xs"
    >
      <p className="text-destructive">{explainConnectionError(raw)}</p>
      <details className="mt-2 text-muted-foreground">
        <summary className="cursor-pointer">Details</summary>
        <p className="mt-1 whitespace-pre-wrap break-words">{raw}</p>
      </details>
    </div>
  );
}
