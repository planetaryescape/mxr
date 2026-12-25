import { HelpCircle } from "lucide-react";

import { ActionKey } from "@/components/ActionKey";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { searchSyntaxRows } from "@/lib/searchSyntax";

export function SyntaxHelp() {
  return (
    <Popover>
      <PopoverTrigger asChild>
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="size-10"
          aria-label="Search tips"
        >
          <HelpCircle className="size-4" />
        </Button>
      </PopoverTrigger>
      <PopoverContent align="end" className="w-80">
        <p className="type-heading mb-2">Narrow a search</p>
        <div className="grid gap-1">
          {searchSyntaxRows.map(([operator, description]) => (
            <div key={operator} className="flex items-center justify-between type-meta gap-3">
              <span className="text-text-1">{operator}</span>
              <span className="text-text-2">{description}</span>
            </div>
          ))}
        </div>
        <p className="mt-3 type-meta text-text-2">
          Press <ActionKey id="shell.search-palette" /> anywhere to search.
        </p>
      </PopoverContent>
    </Popover>
  );
}
