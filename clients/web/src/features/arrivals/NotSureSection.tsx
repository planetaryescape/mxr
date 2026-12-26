import { itemName } from "@/features/mail-actions/undoNotice";
import { Link } from "@tanstack/react-router";
import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { toast } from "sonner";

import { KeyChip } from "@/components/KeyChip";
import { MODE_GLYPHS } from "@/components/ModeMark";
import { Button } from "@/components/ui/button";
import { replyIntent, useComposeUi } from "@/features/compose/composeUiStore";
import { markModeDone } from "@/features/modes/modeDone";
import { definedKeys } from "@/lib/actions/definition";
import { isComposingKey, optionLetter, pressedOverlayKey } from "@/lib/keys/overlayKeys";
import { useKeymapVersion } from "@/state/keymapStore";

import { openMovePicker, performMove } from "./moves";
import { modeThreadPath, SENDER_MODES, type ModeId, type NotSure } from "./types";
import { useTrustHint } from "./useTrustHint";

interface PendingAsk {
  question: NotSure;
  mode: ModeId;
}

export function NotSureSection({ questions, hint }: { questions: NotSure[]; hint?: string }) {
  const [answered, setAnswered] = useState<ReadonlySet<string>>(new Set());
  const settled = useRef(new Set<string>());
  useEffect(() => {
    const listed = new Set(questions.map((question) => question.message_id));
    const gone = [...answered].filter((id) => settled.current.has(id) && !listed.has(id));
    if (gone.length === 0) return;
    for (const id of gone) settled.current.delete(id);
    setAnswered((current) => new Set([...current].filter((id) => !gone.includes(id))));
  }, [questions, answered]);
  const [ask, setAsk] = useState<PendingAsk | null>(null);
  const shown = questions.filter((question) => !answered.has(question.message_id));
  const firstHint = useTrustHint("now.not_sure", hint, shown.length > 0);

  const answer = (question: NotSure, mode: ModeId, sender = false) => {
    firstHint.dismiss();
    setAnswered((current) => new Set(current).add(question.message_id));
    void performMove(
      { messageId: question.message_id, mode, sender, source: "not_sure" },
      { askInToast: false },
    ).then((outcome) => {
      if (!outcome) {
        setAnswered((current) => {
          const next = new Set(current);
          next.delete(question.message_id);
          return next;
        });
        return;
      }
      settled.current.add(question.message_id);
      setAnswered((current) => new Set(current));
      const moved = outcome.correction_id != null && outcome.from !== outcome.to;
      if (moved && !sender && SENDER_MODES.includes(mode)) {
        setAsk({ question, mode });
      }
    });
  };

  if (shown.length === 0 && !ask) return null;
  return (
    <section aria-label="Emails to sort" data-testid="not-sure" className="-mx-3">
      <ul className="grid grid-cols-[minmax(0,1fr)] gap-0.5">
        {shown.map((question, at) => (
          <li key={question.message_id}>
            <NotSureRow question={question} onAnswer={answer} />
            {at === 0 && firstHint.text ? (
              <p
                role="note"
                data-testid="not-sure-hint"
                className="type-meta flex items-start gap-2 px-3 pb-1 text-text-2"
                onKeyDown={(event) => event.key === "Escape" && firstHint.dismiss()}
              >
                <span className="flex-1">
                  <span className="pointer-coarse:hidden">
                    Select one and press its letter to move it. Hold Shift to move everything from
                    that sender.
                  </span>
                  <span className="hidden pointer-coarse:inline">
                    Tap where each email belongs. mxr then asks if that goes for the sender too.
                  </span>
                </span>
                <button
                  type="button"
                  onClick={firstHint.dismiss}
                  className="underline underline-offset-2 hover:text-foreground"
                >
                  Got it
                </button>
              </p>
            ) : null}
          </li>
        ))}
      </ul>
      {ask ? <SenderAsk ask={ask} onDone={() => setAsk(null)} /> : null}
    </section>
  );
}

const replyToQuestion = (question: NotSure) =>
  useComposeUi.getState().openCompose(replyIntent(question.message_id, "single"), "overlay");

const nowKeys = (): ReadonlyMap<string, (question: NotSure) => void> =>
  new Map([
    ...definedKeys("now.done").map((key) => [key, doneWithEmail] as const),
    ...definedKeys("now.reply").map((key) => [key, replyToQuestion] as const),
  ]);

function doneWithEmail(question: NotSure) {
  if (question.mode === "archive") {
    toast.info("Records has no done: records stay filed.");
    return;
  }
  void markModeDone(question.mode, [question.thread_id], {
    name: itemName(question.subject, question.sender_name || question.sender_email),
  });
}

function NotSureRow({
  question,
  onAnswer,
}: {
  question: NotSure;
  onAnswer: (question: NotSure, mode: ModeId, sender: boolean) => void;
}) {
  useKeymapVersion();
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (isComposingKey(event) || event.metaKey || event.ctrlKey || event.altKey) return;
    if (definedKeys("modes.move").includes(event.key)) {
      event.preventDefault();
      openMovePicker({
        messageId: question.message_id,
        label: question.subject || "(no subject)",
        senderLabel: question.sender_name || question.sender_email,
        notSure: {
          mode: question.mode,
          answer: (mode, sender) => onAnswer(question, mode, sender),
        },
      });
      return;
    }
    const direct = question.choices.find(
      (choice) => choice.key && choice.key.toLowerCase() === event.key.toLowerCase(),
    );
    if (direct && event.key.length === 1) {
      event.preventDefault();
      onAnswer(question, direct.mode, event.key !== event.key.toLowerCase());
      return;
    }
    const nowVerb = nowKeys().get(event.key);
    if (nowVerb) {
      event.preventDefault();
      nowVerb(question);
    }
  };
  return (
    <div
      role="group"
      aria-label={question.line}
      tabIndex={0}
      data-keys-owner
      data-testid="not-sure-row"
      onKeyDown={onKeyDown}
      className="group/ask rounded-lg px-3 py-2 outline-none hover:bg-subtle focus-within:bg-subtle focus-visible:ring-2 focus-visible:ring-ring"
    >
      <div className="flex items-baseline justify-between gap-3">
        <p className="type-body min-w-0 flex-1 truncate text-text-2">
          <span className="text-text-1">{question.sender_name || question.sender_email}</span>
          {" · "}
          {question.subject || "(no subject)"}
        </p>
        {question.thread_id ? (
          <Link
            to={modeThreadPath(question.mode, question.thread_id)}
            data-testid="not-sure-open"
            className="type-meta shrink-0 text-text-2 underline decoration-rule underline-offset-2 hover:text-text-1"
          >
            Open email
          </Link>
        ) : null}
      </div>
      <div className="-ml-2 mt-1 flex flex-wrap items-center gap-1">
        {question.choices.map((choice) => {
          const Glyph = MODE_GLYPHS[choice.mode];
          return (
            <Button
              key={choice.mode}
              size="sm"
              variant={choice.mode === question.mode ? "secondary" : "ghost"}
              data-testid={`not-sure-${choice.mode}`}
              aria-current={choice.mode === question.mode ? "true" : undefined}
              onClick={() => onAnswer(question, choice.mode, false)}
              title={choice.mode === question.mode ? `In ${choice.label} now` : undefined}
              className="h-7 gap-1.5 px-2 text-xs"
            >
              <Glyph aria-hidden className="size-3.5 shrink-0" strokeWidth={1.75} />
              {choice.label}
              {choice.key ? (
                <KeyChip className="hidden group-focus-within/ask:inline-flex">
                  {choice.key}
                </KeyChip>
              ) : null}
            </Button>
          );
        })}
      </div>
    </div>
  );
}

function SenderAsk({ ask, onDone }: { ask: PendingAsk; onDone: () => void }) {
  useKeymapVersion();
  const who = ask.question.sender_name || ask.question.sender_email;
  const yes = () => {
    onDone();
    void performMove({
      messageId: ask.question.message_id,
      mode: ask.mode,
      sender: true,
    });
  };
  return (
    <div
      role="group"
      aria-label={`Always for ${who}?`}
      tabIndex={-1}
      data-keys-owner
      data-testid="not-sure-sender-ask"
      ref={(node) => node?.focus()}
      onKeyDown={(event) => {
        if (isComposingKey(event)) return;
        if (pressedOverlayKey(event, "sender-ask.yes")) {
          event.preventDefault();
          yes();
        } else if (pressedOverlayKey(event, "sender-ask.no")) {
          event.preventDefault();
          onDone();
        }
      }}
      className="mt-1 flex flex-wrap items-center gap-2 rounded-md px-2 py-1.5 text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring"
    >
      <span>Always for {who}?</span>
      <Button size="sm" variant="ghost" className="h-7 gap-1.5 px-2" onClick={yes}>
        <KeyChip>{optionLetter("sender-ask.yes")}</KeyChip> Yes
      </Button>
      <Button size="sm" variant="ghost" className="h-7 gap-1.5 px-2" onClick={onDone}>
        <KeyChip>{optionLetter("sender-ask.no")}</KeyChip> No
      </Button>
    </div>
  );
}
