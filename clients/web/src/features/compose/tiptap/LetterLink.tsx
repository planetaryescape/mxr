import type { Editor } from "@tiptap/react";
import { Link2 } from "lucide-react";
import { useId, useState } from "react";

import { Tip } from "@/components/Tip";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";

import { linkAddress } from "./linkAddress";

export function LetterLink({
  editor,
  active,
  disabled,
}: {
  editor: Editor;
  active: boolean;
  disabled: boolean;
}) {
  const id = useId();
  const [open, setOpen] = useState(false);
  const [written, setWritten] = useState("");
  const [refused, setRefused] = useState(false);

  function changeOpen(next: boolean) {
    if (next) {
      setWritten(String(editor.getAttributes("link").href ?? ""));
      setRefused(false);
    }
    setOpen(next);
  }

  function save() {
    const href = linkAddress(written);
    if (!href) {
      setRefused(true);
      return;
    }
    const chain = editor.chain().extendMarkRange("link");
    if (editor.state.selection.empty && !active) {
      chain
        .insertContent({
          type: "text",
          text: written.trim(),
          marks: [{ type: "link", attrs: { href } }],
        })
        .run();
    } else {
      chain.setLink({ href }).run();
    }
    setOpen(false);
  }

  return (
    <Popover open={open} onOpenChange={changeOpen}>
      <Tip label="Link">
        <PopoverTrigger asChild>
          <Button
            type="button"
            variant={active ? "secondary" : "ghost"}
            size="icon-xs"
            className="pointer-coarse:size-11"
            aria-label="Link"
            aria-pressed={active}
            disabled={disabled}
            onMouseDown={(event) => event.preventDefault()}
          >
            <Link2 className="size-3.5" />
          </Button>
        </PopoverTrigger>
      </Tip>
      <PopoverContent
        align="start"
        collisionPadding={12}
        className="p-3"
        aria-label="Link"
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          if (!editor.isDestroyed) editor.commands.focus();
        }}
      >
        <form
          className="space-y-2"
          onSubmit={(event) => {
            event.preventDefault();
            event.stopPropagation();
            save();
          }}
        >
          <Label htmlFor={id}>Web or email address</Label>
          <Input
            id={id}
            value={written}
            placeholder="https://"
            autoComplete="off"
            spellCheck={false}
            aria-invalid={refused}
            aria-describedby={refused ? `${id}-refused` : undefined}
            onChange={(event) => {
              setWritten(event.target.value);
              setRefused(false);
            }}
          />
          {refused ? (
            <p id={`${id}-refused`} role="alert" className="text-xs text-destructive">
              Type a web or email address.
            </p>
          ) : null}
          <div className="flex gap-2">
            <Button type="submit" size="sm">
              {active ? "Change link" : "Add link"}
            </Button>
            {active ? (
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => {
                  editor.chain().extendMarkRange("link").unsetLink().run();
                  setOpen(false);
                }}
              >
                Remove link
              </Button>
            ) : null}
          </div>
        </form>
      </PopoverContent>
    </Popover>
  );
}
