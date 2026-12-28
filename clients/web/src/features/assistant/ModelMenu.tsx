import { Check, ChevronDown } from "lucide-react";

import { assistantToast } from "./assistantToast";
import { useAvailability, useModels, usePickModel } from "./useAssistant";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";

export function ModelMenu() {
  const availability = useAvailability().data;
  const models = useModels().data;
  const pickModel = usePickModel();
  if (!models) return <PlainMark />;

  const current = models.choices.find((choice) => choice.id === models.current);
  const name =
    availability?.available === false
      ? null
      : (current?.label ?? availability?.model ?? models.current ?? null);
  const leavesMachine = current ? current.cloud : availability?.leaves_machine;
  const modelId = current?.id ?? availability?.model;
  const where =
    modelId && leavesMachine !== undefined
      ? leavesMachine
        ? "on the internet"
        : "on this computer"
      : null;
  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        title={
          name && modelId && leavesMachine !== undefined
            ? leavesMachine
              ? `${modelId} runs off this machine: your messages and the mail it reads go to its provider`
              : `${modelId} runs on this machine: nothing leaves it`
            : undefined
        }
        className="type-meta -mx-1 inline-flex min-h-6 max-w-full items-center gap-0.5 rounded-sm px-1 text-text-2 pointer-coarse:min-h-11 outline-none hover:text-text-1 focus-visible:text-text-1 focus-visible:ring-1 focus-visible:ring-signal"
      >
        {name ? <span className="sr-only">Model:</span> : null}{" "}
        <span className="truncate">
          {name ?? "Choose a model"}
          {name && where ? ` · ${where}` : null}
        </span>
        {name ? <span className="sr-only">. Change it</span> : null}
        <ChevronDown className="size-3 shrink-0" strokeWidth={1.75} aria-hidden="true" />
      </DropdownMenuTrigger>
      <DropdownMenuContent side="top" align="start" className="w-72">
        <p className="type-meta px-2 py-1.5 text-text-3">
          Used from your next message. A model on the internet receives your messages and the mail
          the assistant reads.
        </p>
        {models.choices.map((choice) => (
          <DropdownMenuItem
            key={choice.id}
            disabled={!choice.available}
            onSelect={() =>
              pickModel.mutate(choice.id, {
                onError: (error) =>
                  assistantToast.error(error instanceof Error ? error.message : String(error)),
              })
            }
            className="flex-col items-stretch gap-0.5 data-[disabled]:opacity-100"
          >
            <span className="flex items-center gap-2">
              <span
                className={choice.available ? "type-body text-text-1" : "type-body text-text-3"}
              >
                {choice.label}
              </span>
              <span className="type-meta text-text-3">
                {choice.cloud ? "on the internet" : "on this computer"}
              </span>
              {choice.id === models.current ? (
                <Check
                  className="ml-auto size-3.5 text-text-1"
                  strokeWidth={1.75}
                  aria-label="In use"
                />
              ) : null}
            </span>
            {choice.unavailable_reason ? (
              <span className="type-meta break-words text-text-3">{choice.unavailable_reason}</span>
            ) : null}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

function PlainMark() {
  const data = useAvailability().data;
  if (!data?.available || !data.model) return null;
  return (
    <span
      title={
        data.leaves_machine
          ? `${data.model} runs off this machine: your messages and the mail it reads go to its provider`
          : `${data.model} runs on this machine: nothing leaves it`
      }
    >
      {data.model} · {data.leaves_machine ? "on the internet" : "on this computer"}
    </span>
  );
}
