import * as DialogPrimitive from "@radix-ui/react-dialog";
import { X } from "lucide-react";
import * as React from "react";

import { focusActivePane } from "@/lib/keys/focusPane";
import { cursorIsInText, isFieldOutsideLetter } from "@/lib/keys/letterFocus";
import { cn } from "@/lib/utils";

import { overlayMotion, scrimMotion, sheetMotion } from "./motion";

const PICKER_TOP = "top-[14vh] translate-y-0";

const Dialog = DialogPrimitive.Root;
const DialogTrigger = DialogPrimitive.Trigger;
const DialogPortal = DialogPrimitive.Portal;
const DialogClose = DialogPrimitive.Close;

const DialogOverlay = React.forwardRef<
  React.ElementRef<typeof DialogPrimitive.Overlay>,
  React.ComponentPropsWithoutRef<typeof DialogPrimitive.Overlay>
>(({ className, ...props }, ref) => (
  <DialogPrimitive.Overlay
    ref={ref}
    className={cn(
      "fixed inset-0 z-50 bg-scrim data-[state=open]:animate-in data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=open]:fade-in-0",
      scrimMotion,
      className,
    )}
    {...props}
  />
));
DialogOverlay.displayName = DialogPrimitive.Overlay.displayName;

const TOASTS = "[data-sonner-toaster]";

function isSelectableTextInput(
  target: EventTarget | null,
): target is HTMLInputElement | HTMLTextAreaElement {
  if (target instanceof HTMLTextAreaElement) return true;
  return (
    target instanceof HTMLInputElement &&
    /^(text|search|url|tel|password|email|)$/.test(target.type)
  );
}

const DialogContent = React.forwardRef<
  React.ElementRef<typeof DialogPrimitive.Content>,
  React.ComponentPropsWithoutRef<typeof DialogPrimitive.Content>
>((allProps, ref) => {
  const {
    className,
    children,
    onBlurCapture,
    onCloseAutoFocus,
    onEscapeKeyDown,
    onFocus,
    onFocusCapture,
    onInteractOutside,
    ...props
  } = allProps;
  const openedFrom = React.useRef<HTMLElement | null>(null);
  const backTo = React.useRef<HTMLElement | null>(null);
  const savedSelection = React.useRef<{
    input: HTMLInputElement | HTMLTextAreaElement;
    start: number;
    end: number;
  } | null>(null);
  return (
    <DialogPortal>
      <DialogOverlay />
      <DialogPrimitive.Content
        ref={ref}
        onBlurCapture={(event) => {
          onBlurCapture?.(event);
          if (!isSelectableTextInput(event.target)) {
            savedSelection.current = null;
            return;
          }
          const to = event.relatedTarget;
          if (!to || (to instanceof Element && to.closest(TOASTS))) {
            savedSelection.current = {
              input: event.target,
              start: event.target.selectionStart ?? event.target.value.length,
              end: event.target.selectionEnd ?? event.target.value.length,
            };
          } else {
            savedSelection.current = null;
          }
        }}
        onFocusCapture={(event) => {
          onFocusCapture?.(event);
          const saved = savedSelection.current;
          if (!saved || saved.input !== event.target) return;
          savedSelection.current = null;
          const { input, start, end } = saved;
          queueMicrotask(() => {
            if (document.activeElement === input) {
              input.setSelectionRange(start, end);
            }
          });
        }}
        onFocus={(event) => {
          onFocus?.(event);
          const from = event.relatedTarget;
          if (event.currentTarget.contains(from)) return;
          if (from) openedFrom.current = isFieldOutsideLetter(from) ? from : null;
        }}
        onInteractOutside={(event) => {
          onInteractOutside?.(event);
          if (event.target instanceof Element && event.target.closest(TOASTS))
            event.preventDefault();
        }}
        onEscapeKeyDown={(event) => {
          onEscapeKeyDown?.(event);
          backTo.current = event.defaultPrevented ? null : openedFrom.current;
        }}
        onCloseAutoFocus={(event) => {
          const field = backTo.current;
          openedFrom.current = null;
          backTo.current = null;
          onCloseAutoFocus?.(event);
          if (cursorIsInText()) event.preventDefault();
          if (event.defaultPrevented) return;
          requestAnimationFrame(() => {
            if (document.activeElement !== document.body) return;
            if (isFieldOutsideLetter(field)) field.focus({ preventScroll: true });
            else focusActivePane();
          });
        }}
        className={cn(
          "fixed left-1/2 top-1/2 z-50 grid max-h-[85dvh] w-[calc(100vw-2rem)] max-w-lg -translate-x-1/2 -translate-y-1/2 gap-4 overflow-y-auto border border-border bg-popover p-6 text-popover-foreground shadow-2xl data-[state=open]:animate-in data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=open]:fade-in-0 sm:w-full rounded-2xl",
          overlayMotion,
          sheetMotion,
          className,
        )}
        {...props}
      >
        {children}
        <DialogPrimitive.Close className="absolute right-3 top-3 flex size-8 items-center justify-center rounded-sm text-text-2 ring-offset-background transition-opacity hover:text-text-1 focus:outline-none focus:ring-2 focus:ring-ring focus:ring-offset-2 disabled:pointer-events-none">
          <X className="size-4" />
          <span className="sr-only">Close</span>
        </DialogPrimitive.Close>
      </DialogPrimitive.Content>
    </DialogPortal>
  );
});
DialogContent.displayName = DialogPrimitive.Content.displayName;

const DialogHeader = ({ className, ...props }: React.HTMLAttributes<HTMLDivElement>) => (
  <div className={cn("flex flex-col gap-1.5 text-left", className)} {...props} />
);
DialogHeader.displayName = "DialogHeader";

const DialogFooter = ({ className, ...props }: React.HTMLAttributes<HTMLDivElement>) => (
  <div
    className={cn("flex flex-col-reverse gap-2 sm:flex-row sm:justify-end", className)}
    {...props}
  />
);
DialogFooter.displayName = "DialogFooter";

const DialogTitle = React.forwardRef<
  React.ElementRef<typeof DialogPrimitive.Title>,
  React.ComponentPropsWithoutRef<typeof DialogPrimitive.Title>
>(({ className, ...props }, ref) => (
  <DialogPrimitive.Title
    ref={ref}
    className={cn("text-md font-semibold leading-none tracking-tight", className)}
    {...props}
  />
));
DialogTitle.displayName = DialogPrimitive.Title.displayName;

const DialogDescription = React.forwardRef<
  React.ElementRef<typeof DialogPrimitive.Description>,
  React.ComponentPropsWithoutRef<typeof DialogPrimitive.Description>
>(({ className, ...props }, ref) => (
  <DialogPrimitive.Description
    ref={ref}
    className={cn("text-xs text-muted-foreground", className)}
    {...props}
  />
));
DialogDescription.displayName = DialogPrimitive.Description.displayName;

export {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogOverlay,
  DialogPortal,
  DialogTitle,
  DialogTrigger,
  PICKER_TOP,
};
