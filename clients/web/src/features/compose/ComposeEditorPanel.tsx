import { FilePlus2, Loader2, Paperclip, Trash2, X } from "lucide-react";
import {
  lazy,
  Suspense,
  useId,
  useEffect,
  useEffectEvent,
  useRef,
  useState,
  type DragEvent,
  type KeyboardEvent,
} from "react";

import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Badge } from "@/components/ui/badge";
import { withKey } from "@/lib/actions/definition";
import { Tip } from "@/components/Tip";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { useLlmStatus } from "@/features/llm/useLlmStatus";
import { cn } from "@/lib/utils";
import { setLetterControls } from "@/state/letterControlsStore";
import { useUiPrefs } from "@/state/uiPrefsStore";
import { ComposeActionBar, type TextChoice } from "./ComposeActionBar";
import { ComposeIssueSummary } from "./ComposeIssueSummary";
import { ComposeTopBar, FromControl } from "./ComposeTopBar";
import { DraftHelpLine } from "./DraftHelpLine";
import { DraftProof } from "./DraftProof";
import { DraftSyncBanner } from "./DraftSyncBanner";
import { proofRuns } from "./assist/proof";
import { RecipientField } from "./RecipientField";
import { SendConfirmDialog } from "./SendConfirmDialog";
import { SendLaterDialog } from "./SendLaterDialog";
import { SignaturePicker } from "./SignaturePicker";
import { SnippetPicker } from "./SnippetPicker";
import { droppedFiles } from "./session/useComposeAttachments";
import type { ComposeController, ComposeUploadProgress } from "./useComposeSession";
import { returnWhenControlGoes } from "@/lib/keys/letterFocus";
import { pressedOverlayKey } from "@/lib/keys/overlayKeys";
import { useKeymapVersion } from "@/state/keymapStore";

const CodeMirrorComposeEditor = lazy(() =>
  import("./codemirror/CodeMirrorComposeEditor").then((module) => ({
    default: module.CodeMirrorComposeEditor,
  })),
);
const TiptapComposeEditor = lazy(() =>
  import("./tiptap/TiptapComposeEditor").then((module) => ({
    default: module.TiptapComposeEditor,
  })),
);

const REMIND_DIALOG_PRESETS = [
  { label: "Tomorrow 9am", input: "tomorrow 9am" },
  { label: "In 3 days", input: "in 3 days" },
  { label: "Next monday 9am", input: "next monday 9am" },
] as const;

function textChoices(controller: ComposeController): readonly TextChoice[] | undefined {
  if (controller.staleWorkspace)
    return [
      { label: "Copy the text", onChoose: controller.copyStaleText },
      { label: "Start again", onChoose: controller.startAgain },
    ];
  if (controller.sentElsewhere)
    return [{ label: "Keep as a new draft", onChoose: controller.keepAsNewDraft }];
  if (!controller.draft?.recoverySourcePath) return undefined;
  return [
    { label: "Keep this text", onChoose: controller.keepThisText },
    {
      label: "Open the saved draft",
      onChoose: () => void controller.handleRefreshClick(),
    },
  ];
}

export function ComposeEditorPanel({
  controller,
  inline = false,
}: {
  controller: ComposeController;
  inline?: boolean;
}) {
  const canWrite = useLlmStatus().enabled;
  useKeymapVersion();
  const editorPreference = useUiPrefs((state) => {
    const key = controller.draft?.draftId ?? controller.draft?.draftPath ?? controller.intent.key;
    return state.composeEditorByDraft[key] ?? state.composeEditor;
  });
  const setComposeEditorForDraft = useUiPrefs((state) => state.setComposeEditorForDraft);

  const [dragActive, setDragActive] = useState(false);
  const dragDepth = useRef(0);
  const [returns, setReturns] = useState(0);
  const quiet = controller.intent.quiet === true;
  const { headersOpen, setHeadersOpen } = controller;
  const headersId = useId();
  const editRecipientsButton = useRef<HTMLButtonElement>(null);
  const setSelection = controller.setSelection;
  useEffect(() => {
    if (editorPreference === "tiptap") setSelection(null);
  }, [editorPreference, setSelection]);

  const locked = controller.changingAudience || controller.sendLocked;
  const lockedRef = useRef(locked);
  const focusEditor = useEffectEvent(controller.focusEditor);
  useEffect(() => {
    const unlocked = lockedRef.current && !locked;
    lockedRef.current = locked;
    if (unlocked && !focusIsTaken()) focusEditor();
  }, [locked]);

  useEffect(returnWhenControlGoes);

  const { draft } = controller;
  if (!draft) return null;
  const draftEditorKey = draft.draftId ?? draft.draftPath ?? controller.intent.key;
  const conflictChoice = controller.localCopyChoice?.mode === "conflict";

  function backToLetter(event: Event) {
    if (lockedRef.current) return;
    event.preventDefault();
    controller.focusEditor();
  }

  function onDragEnter(event: DragEvent<HTMLDivElement>) {
    if (conflictChoice || !hasFiles(event.dataTransfer)) return;
    event.preventDefault();
    dragDepth.current += 1;
    setDragActive(true);
  }

  function onDragOver(event: DragEvent<HTMLDivElement>) {
    if (conflictChoice || !hasFiles(event.dataTransfer)) return;
    event.preventDefault();
  }

  function onDragLeave(event: DragEvent<HTMLDivElement>) {
    if (conflictChoice || !hasFiles(event.dataTransfer)) return;
    dragDepth.current = Math.max(0, dragDepth.current - 1);
    if (dragDepth.current === 0) setDragActive(false);
  }

  function onDrop(event: DragEvent<HTMLDivElement>) {
    if (conflictChoice || !hasFiles(event.dataTransfer)) return;
    event.preventDefault();
    dragDepth.current = 0;
    setDragActive(false);
    const { files, folders } = droppedFiles(event.dataTransfer);
    void controller.addFiles(files, folders);
  }

  const folded = quiet && !headersOpen;
  const audience = draft.frontmatter.to.trim() || "Add recipient";
  const replyAll =
    draft.draftIntent === "reply" || draft.draftIntent === "reply_all"
      ? draft.draftIntent === "reply_all"
      : controller.intent.kind === "reply_all";
  const replyKind = replyAll ? "Reply all" : "Reply";
  const isReply =
    draft.draftIntent === "reply" ||
    draft.draftIntent === "reply_all" ||
    controller.intent.kind === "reply" ||
    controller.intent.kind === "reply_all";
  const replyAudienceControl = isReply ? (
    <Button
      variant="ghost"
      size="sm"
      className="h-7 px-2 text-xs font-normal text-text-2 pointer-coarse:h-11"
      disabled={controller.busy || controller.changingAudience}
      onClick={() => void controller.requestReplyAudience(!replyAll)}
    >
      {replyAll ? "Reply to sender only" : "Reply to all"}
    </Button>
  ) : null;

  return (
    <div
      className={cn(
        "flex min-w-0 flex-1 flex-col",
        inline ? "overflow-hidden" : "scroll-pb-28 overflow-x-hidden overflow-y-auto",
      )}
      onKeyDown={controller.handleComposeKeyDown}
      inert={controller.changingAudience || undefined}
    >
      {folded ? (
        <div
          className="shrink-0 border-b border-border"
          data-testid="compose-summary"
          role="group"
          aria-label="Reply audience and sender"
        >
          <div className="mx-auto flex min-h-10 w-full max-w-[860px] flex-wrap items-center gap-x-2 px-4 py-1.5 text-xs">
            <Button
              ref={editRecipientsButton}
              variant="ghost"
              size="sm"
              className="h-auto min-h-7 min-w-0 flex-[1_1_18rem] justify-start px-1 text-left font-normal pointer-coarse:min-h-11"
              onClick={() => {
                setHeadersOpen(true);
                controller.setShowCc(Boolean(draft.frontmatter.cc.trim()));
                controller.setShowBcc(Boolean(draft.frontmatter.bcc.trim()));
                requestAnimationFrame(() => controller.toInputRef.current?.focus());
              }}
              aria-label={`Edit recipients: To ${audience}, ${replyKind}`}
              aria-expanded={headersOpen}
            >
              <span className="line-clamp-2 min-w-0 whitespace-normal text-foreground [overflow-wrap:anywhere]">
                To {audience}
              </span>
              <span className="shrink-0 text-muted-foreground">· {replyKind}</span>
            </Button>
            <div aria-label="From account" className="min-w-0 max-w-full max-sm:flex-[1_1_10rem]">
              <FromControl
                accounts={controller.runtimeAccounts}
                value={draft.accountId}
                onChange={controller.updateAccount}
                addresses={controller.accountAddresses}
                fromAddress={draft.frontmatter.from}
                onFromChange={(email) => controller.updateFrontmatter("from", email)}
              />
            </div>
            {replyAudienceControl}
          </div>
        </div>
      ) : null}
      {controller.localCopyChoice ? (
        <div
          role="alert"
          data-testid="unsaved-copy-choice"
          data-choice-mode={controller.localCopyChoice.mode}
          className="shrink-0 border-b border-warning/40 bg-warning/10 px-5 py-2.5 text-xs"
        >
          <div className="mx-auto max-w-[860px] space-y-2">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="font-medium text-foreground">
                {controller.localCopyChoice.mode === "conflict"
                  ? "This browser has unsaved text that differs from the saved draft. Choose which text to keep."
                  : "Recovered unsaved text from this browser. The saved draft has different text."}
              </span>
              <div className="flex shrink-0 flex-wrap items-center gap-2">
                <Button
                  type="button"
                  variant="outline"
                  size="xs"
                  onClick={controller.chooseSavedDraft}
                >
                  Keep saved draft
                </Button>
                {controller.localCopyChoice.copies.map((copy, index) => (
                  <Button
                    key={`${copy.tabId}-${copy.savedAt}`}
                    type="button"
                    variant="secondary"
                    size="xs"
                    onClick={() => controller.chooseUnsavedCopy(copy)}
                  >
                    {controller.localCopyChoice && controller.localCopyChoice.copies.length > 1
                      ? `Use unsaved copy ${index + 1}`
                      : "Use unsaved copy"}
                  </Button>
                ))}
              </div>
            </div>
            <div className="grid gap-2 sm:grid-cols-2">
              <div className="rounded-md border border-border bg-background/80 p-2">
                <div className="text-2xs font-medium text-muted-foreground">Saved draft</div>
                <p className="mt-1 line-clamp-3 whitespace-pre-wrap break-words text-foreground">
                  {controller.localCopyChoice.saved.bodyMarkdown || "(empty)"}
                </p>
              </div>
              {controller.localCopyChoice.copies.map((copy, index) => (
                <div
                  key={`${copy.tabId}-${copy.savedAt}-preview`}
                  className="rounded-md border border-border bg-background/80 p-2"
                >
                  <div className="text-2xs font-medium text-muted-foreground">
                    {controller.localCopyChoice && controller.localCopyChoice.copies.length > 1
                      ? `Unsaved copy ${index + 1}`
                      : "Unsaved copy"}
                  </div>
                  <p className="mt-1 line-clamp-3 whitespace-pre-wrap break-words text-foreground">
                    {copy.bodyMarkdown || "(empty)"}
                  </p>
                </div>
              ))}
            </div>
          </div>
        </div>
      ) : null}
      {draft.draftId && draft.revision != null && !draft.recoverySourcePath ? (
        <DraftSyncBanner
          draftId={draft.draftId}
          revision={draft.revision}
          onResolvedRemote={({ deleted }) => {
            if (deleted) {
              void controller.closeDeletedDraft();
            } else {
              controller.handleRefreshClick();
            }
          }}
        />
      ) : null}
      {folded ? null : (
        <>
          <ComposeTopBar
            title={controller.intent.title}
            busy={controller.busy}
            locked={controller.locked}
            canServerSave={controller.canServerSave}
            recovery={Boolean(controller.draft?.recoverySourcePath)}
            onRecovery={
              controller.draft?.preservedRecoveryPath ? controller.handleRecoveryClick : undefined
            }
            onRefresh={controller.handleRefreshClick}
            onServerSave={controller.handleServerSaveClick}
            onDiscard={controller.requestDiscard}
            accounts={controller.runtimeAccounts}
            accountId={draft.accountId}
            onAccountChange={controller.updateAccount}
            addresses={controller.accountAddresses}
            fromAddress={draft.frontmatter.from}
            onFromChange={(email) => controller.updateFrontmatter("from", email)}
          />

          <div className="shrink-0 border-b border-border">
            <div id={headersId} className="mx-auto w-full max-w-[860px] px-4 py-1.5">
              {quiet ? (
                <div className="flex items-center justify-end gap-2">
                  {replyAudienceControl}
                  <Button
                    variant="ghost"
                    size="xs"
                    onClick={() => {
                      setHeadersOpen(false);
                      requestAnimationFrame(() => editRecipientsButton.current?.focus());
                    }}
                    aria-label="Done editing recipients"
                    aria-controls={headersId}
                    aria-expanded={headersOpen}
                  >
                    Done
                  </Button>
                </div>
              ) : null}
              <RecipientField
                label="To"
                value={draft.frontmatter.to}
                inputRef={controller.toInputRef}
                onChange={(value) => controller.updateFrontmatter("to", value)}
                onBlur={controller.markRecipientsTouched}
                disabled={conflictChoice}
                trailing={
                  <>
                    {!controller.showCc ? (
                      <Tip label={withKey("Add Cc", "compose.add-cc")}>
                        <Button
                          variant="ghost"
                          size="xs"
                          tabIndex={-1}
                          disabled={conflictChoice}
                          onMouseDown={(event) => event.preventDefault()}
                          onClick={controller.revealCc}
                        >
                          Cc
                        </Button>
                      </Tip>
                    ) : null}
                    {!controller.showBcc ? (
                      <Tip label={withKey("Add Bcc", "compose.add-bcc")}>
                        <Button
                          variant="ghost"
                          size="xs"
                          tabIndex={-1}
                          disabled={conflictChoice}
                          onMouseDown={(event) => event.preventDefault()}
                          onClick={controller.revealBcc}
                        >
                          Bcc
                        </Button>
                      </Tip>
                    ) : null}
                  </>
                }
              />
              <Collapsible open={controller.showCc} onOpenChange={controller.setShowCc}>
                <CollapsibleContent>
                  <RecipientField
                    label="Cc"
                    value={draft.frontmatter.cc}
                    inputRef={controller.ccInputRef}
                    onChange={(value) => controller.updateFrontmatter("cc", value)}
                    onBlur={controller.markRecipientsTouched}
                    disabled={conflictChoice}
                  />
                </CollapsibleContent>
              </Collapsible>
              <Collapsible open={controller.showBcc} onOpenChange={controller.setShowBcc}>
                <CollapsibleContent>
                  <RecipientField
                    label="Bcc"
                    value={draft.frontmatter.bcc}
                    inputRef={controller.bccInputRef}
                    onChange={(value) => controller.updateFrontmatter("bcc", value)}
                    onBlur={controller.markRecipientsTouched}
                    disabled={conflictChoice}
                  />
                </CollapsibleContent>
              </Collapsible>
              <div className="mt-1 grid grid-cols-[3.25rem_minmax(0,1fr)] items-center gap-3 border-t border-border/60 px-1 pt-1.5">
                <Label
                  htmlFor="compose-subject"
                  className="text-right text-xs font-medium text-muted-foreground"
                >
                  Subject
                </Label>
                <Input
                  id="compose-subject"
                  value={draft.frontmatter.subject}
                  disabled={conflictChoice}
                  onChange={(event) => controller.updateFrontmatter("subject", event.target.value)}
                  placeholder="Subject"
                  className="h-9 bg-input text-md font-medium"
                />
              </div>
            </div>
          </div>
        </>
      )}

      <DraftHelpLine
        offered={canWrite}
        open={controller.helpOpen}
        onOpen={controller.openHelp}
        onClose={controller.closeHelp}
        instruction={controller.instruction}
        onInstructionChange={controller.setInstruction}
        placeholder={controller.placeholder}
        adjust={controller.adjust}
        onToggleAdjust={controller.toggleAdjust}
        onSubmit={
          controller.proofOpen ? () => controller.again(controller.instruction) : controller.submit
        }
        onPolish={controller.polish}
        generating={controller.generating}
        focusNonce={controller.focusNonce}
        disabled={controller.busy || conflictChoice}
        model={controller.model}
        defaultModel={controller.defaultModel}
        modelChoices={controller.modelChoices}
        onModelChange={controller.setModel}
      />

      <div
        role="group"
        aria-label="Message body"
        className={
          inline
            ? "relative flex min-h-40 flex-[1_0_auto] flex-col overflow-visible sm:min-h-[320px]"
            : "relative min-h-24 flex-1 overflow-hidden"
        }
        onKeyDownCapture={(event) => {
          if (!controller.canUndoAccept || !isUndoChord(event)) return;
          event.preventDefault();
          event.stopPropagation();
          controller.undoAccept();
        }}
        onDragEnter={onDragEnter}
        onDragOver={onDragOver}
        onDragLeave={onDragLeave}
        onDrop={onDrop}
      >
        {controller.proofOpen && controller.version ? (
          <div className="mx-auto h-full w-full max-w-[860px]">
            <DraftProof
              runs={proofRuns(
                controller.version.proposal.changes,
                controller.version.proposal.gaps,
              )}
              gapCount={controller.version.proposal.gaps.length}
              provenance={controller.version.proposal.provenance}
              versionIndex={controller.versionIndex}
              versionCount={controller.versionCount}
              stale={controller.stale}
              onAccept={controller.accept}
              onKeep={controller.keepMine}
              onStep={controller.stepVersion}
              onAgain={() => controller.again()}
              onRetryModel={controller.againWithModel}
              modelChoices={controller.modelChoices}
              defaultModel={controller.defaultModel}
              generating={controller.generating}
              onRevise={controller.openHelp}
              styleMarks={controller.version.proposal.style_marks}
              styleScore={controller.version.proposal.style_score}
            />
          </div>
        ) : null}
        <div
          className={cn("mx-auto w-full max-w-[860px]", inline ? "flex flex-1 flex-col" : "h-full")}
          hidden={controller.proofOpen}
        >
          <Suspense
            fallback={
              <div className="flex h-full items-center justify-center text-xs text-muted-foreground">
                Loading editor…
              </div>
            }
          >
            {editorPreference === "tiptap" ? (
              <TiptapComposeEditor
                focusNonce={controller.editorFocusNonce + returns}
                cursorTarget={controller.cursorTarget}
                value={draft.bodyMarkdown}
                forwards={draft.draftIntent === "forward"}
                onChange={controller.updateBody}
                onSave={controller.handleSaveClick}
                onSend={controller.requestSend}
                onSendAndArchive={
                  controller.intent.messageId ? controller.requestSendAndArchive : undefined
                }
                onDiscard={controller.requestDiscard}
                inline={inline}
                readOnly={locked || conflictChoice}
              />
            ) : (
              <CodeMirrorComposeEditor
                key={editorPreference}
                vimKeys={editorPreference === "codemirror-vim"}
                focusNonce={controller.editorFocusNonce + returns}
                cursorTarget={controller.cursorTarget}
                value={draft.bodyMarkdown}
                onChange={controller.updateBody}
                onSave={controller.handleSaveClick}
                onSend={controller.requestSend}
                onDiscard={controller.requestDiscard}
                onClose={() => void controller.requestClose()}
                onSelectionChange={controller.setSelection}
                modelSpans={draft.modelSpans}
                quiet={quiet}
                inline={inline}
                readOnly={locked || conflictChoice}
              />
            )}
          </Suspense>
        </div>
        {dragActive ? (
          <div className="absolute inset-0 z-20 flex items-center justify-center bg-scrim">
            <div className="border border-primary bg-popover px-5 py-4 text-center shadow-xl">
              <FilePlus2 className="mx-auto mb-2 size-6 text-primary" />
              <div className="text-sm font-medium">Drop files to attach</div>
              <div className="mt-1 text-xs text-muted-foreground">
                mxr stores a local copy for this draft.
              </div>
            </div>
          </div>
        ) : null}
      </div>

      {controller.collaboratorSuggestions.length > 0 ? (
        <div className={cn("shrink-0 border-t border-border", inline && "max-sm:hidden")}>
          <div className="mx-auto flex w-full max-w-[860px] flex-wrap items-center gap-1.5 px-5 py-1.5 text-2xs text-muted-foreground">
            <span>Maybe cc:</span>
            {controller.collaboratorSuggestions.map((suggestion) => (
              <button
                key={suggestion.email}
                type="button"
                className="rounded-sm border border-border bg-muted/40 px-2 py-0.5 text-2xs text-foreground hover:border-primary/50 hover:bg-muted"
                title={suggestion.reason}
                aria-label={`Add ${suggestion.email} to Cc`}
                onClick={() => controller.addCc(suggestion.email)}
              >
                {suggestion.display_name || suggestion.email}
              </button>
            ))}
          </div>
        </div>
      ) : null}

      <div
        ref={setLetterControls}
        className={cn("shrink-0", !inline && "sticky bottom-0 z-10 bg-ink-overlay")}
      >
        <Collapsible
          open={controller.signatureFoldOpen}
          onOpenChange={controller.setSignatureFoldOpen}
          data-signatures-open={controller.signatureFoldOpen ? "" : undefined}
          onKeyDown={(event) => {
            if (event.key !== "Escape" || !controller.signatureFoldOpen) return;
            event.preventDefault();
            controller.setSignatureFoldOpen(false);
            controller.focusEditor();
          }}
          className={cn(
            "shrink-0 border-t border-border",
            !inline && "[@media(max-height:600px)]:hidden",
          )}
        >
          <div className="mx-auto w-full max-w-[860px] px-5">
            <CollapsibleTrigger asChild>
              <Button variant="ghost" size="sm" className="h-8 px-1 text-xs text-muted-foreground">
                Signature
              </Button>
            </CollapsibleTrigger>
            <CollapsibleContent>
              <div className="flex flex-wrap gap-2 pb-2" aria-label="Saved signatures">
                {controller.signatureList.length ? (
                  controller.signatureList.map((signature) => (
                    <Button
                      key={signature.id}
                      type="button"
                      variant="outline"
                      size="sm"
                      onClick={() => {
                        controller.insertSignature(signature.body);
                        controller.focusEditor();
                      }}
                    >
                      {signature.name}
                    </Button>
                  ))
                ) : (
                  <p className="py-1 text-xs text-muted-foreground">No saved signatures.</p>
                )}
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  onClick={() => controller.setSignaturePickerOpen(true)}
                >
                  Browse signatures…
                </Button>
              </div>
            </CollapsibleContent>
          </div>
        </Collapsible>

        {draft.frontmatter.attach.length > 0 ||
        controller.uploadProgress.length > 0 ||
        controller.visibleIssues.length > 0 ? (
          <div className="shrink-0 border-t border-border">
            <div className="mx-auto w-full max-w-[860px] space-y-2 px-5 py-2">
              {draft.frontmatter.attach.length > 0 || controller.uploadProgress.length > 0 ? (
                <AttachmentList
                  attachments={draft.frontmatter.attach}
                  uploads={controller.uploadProgress}
                  onCancelUpload={controller.cancelUpload}
                  onRemove={controller.removeAttachment}
                />
              ) : null}
              <ComposeIssueSummary issues={controller.visibleIssues} />
            </div>
          </div>
        ) : null}

        <ComposeActionBar
          onSend={controller.requestSend}
          onSendLater={controller.requestSendLater}
          onSendAndArchive={
            controller.intent.messageId ? controller.requestSendAndArchive : undefined
          }
          onSendAndRemind={controller.requestSendAndRemind}
          onSendAndRemindCustom={() => controller.setRemindDialogOpen(true)}
          onAttach={controller.handleAttachShortcut}
          uploading={controller.uploading}
          busy={controller.busy}
          locked={controller.locked}
          saveStatus={controller.saveStatus}
          dirty={controller.dirty}
          saveError={controller.saveError}
          onRetrySave={controller.retrySave}
          choices={textChoices(controller)}
          editorPreference={editorPreference}
          onEditorChange={(editor) => setComposeEditorForDraft(draftEditorKey, editor)}
          onReturnToLetter={() => setReturns((count) => count + 1)}
          onOpenSnippets={() => controller.setSnippetPickerOpen(true)}
          onOpenSignatures={() => controller.setSignaturePickerOpen(true)}
          onDiscard={folded ? controller.requestDiscard : undefined}
        />
      </div>

      <input
        ref={controller.fileInputRef}
        type="file"
        multiple
        aria-label="Attach files"
        tabIndex={-1}
        className="sr-only"
        onChange={(event) => {
          if (event.currentTarget.files) void controller.addFiles(event.currentTarget.files);
          event.currentTarget.value = "";
        }}
      />

      <AlertDialog
        open={Boolean(controller.audiencePreview)}
        onOpenChange={(open) => {
          if (!open && !controller.changingAudience) controller.cancelReplyAudience();
        }}
      >
        <AlertDialogContent onCloseAutoFocus={backToLetter}>
          <AlertDialogHeader>
            <AlertDialogTitle>
              Change to{" "}
              {controller.audiencePreview?.session.kind === "reply_all" ? "reply all" : "reply"}?
            </AlertDialogTitle>
            <AlertDialogDescription>
              Review the final recipients before changing this draft.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <div className="space-y-2 text-sm">
            {(["to", "cc", "bcc"] as const).map((field) => {
              const value = controller.audiencePreview?.session.frontmatter[field]?.trim();
              return value ? (
                <p key={field}>
                  <span className="text-muted-foreground">{field.toUpperCase()}:</span> {value}
                </p>
              ) : null;
            })}
          </div>
          <AlertDialogFooter>
            <AlertDialogCancel disabled={controller.changingAudience}>
              Keep current audience
            </AlertDialogCancel>
            <AlertDialogAction
              disabled={controller.changingAudience}
              onClick={(event) => {
                event.preventDefault();
                void controller.confirmReplyAudience();
              }}
            >
              {controller.changingAudience ? "Updating…" : "Change audience"}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
      <SendConfirmDialog
        open={controller.sendConfirmOpen}
        onOpenChange={controller.setSendConfirmOpen}
        frontmatter={draft.frontmatter}
        fromAddress={
          draft.frontmatter.from || controller.selectedAccount?.email || "the selected account"
        }
        sending={controller.sending}
        safetyReport={controller.safetyReport}
        safetyCheckError={controller.safetyCheckError}
        collaborators={controller.collaboratorSuggestions}
        onAddCc={controller.addCc}
        onConfirm={(override) => void controller.confirmSend(override)}
        onCloseAutoFocus={backToLetter}
      />
      <SnippetPicker
        open={controller.snippetPickerOpen}
        onOpenChange={controller.setSnippetPickerOpen}
        snippets={controller.snippetList}
        onInsert={controller.insertSnippet}
        onCloseAutoFocus={backToLetter}
      />
      <SignaturePicker
        open={controller.signaturePickerOpen}
        onOpenChange={controller.setSignaturePickerOpen}
        signatures={controller.signatureList}
        onInsert={controller.insertSignature}
        onCloseAutoFocus={backToLetter}
      />
      <SendLaterDialog
        open={controller.sendLaterOpen}
        onOpenChange={controller.setSendLaterOpen}
        scheduling={controller.scheduling}
        onConfirm={(at, label) => controller.scheduleSend(at, label)}
        onCloseAutoFocus={backToLetter}
      />
      <SendLaterDialog
        open={controller.remindDialogOpen}
        onOpenChange={controller.setRemindDialogOpen}
        scheduling={controller.busy}
        onConfirm={controller.requestSendAndRemind}
        title="Send and remind me"
        description="Send now. If nobody replies by this time, mxr reminds you."
        confirmLabel="Send and set reminder"
        presets={REMIND_DIALOG_PRESETS}
        onCloseAutoFocus={backToLetter}
      />
      <DiscardConfirmDialog
        saved={controller.draft?.revision != null}
        recovery={Boolean(controller.draft?.recoverySourcePath)}
        open={controller.discardConfirmOpen}
        onOpenChange={controller.setDiscardConfirmOpen}
        discarding={controller.discarding}
        onConfirm={controller.discardDraft}
        onKept={controller.focusEditor}
      />
    </div>
  );
}

function focusIsTaken(): boolean {
  const active = document.activeElement;
  if (!active || active.querySelector("[data-compose-surface]")) return false;
  return !active.closest("[data-compose-surface]") || active.matches("input, textarea, select");
}

function AttachmentList({
  attachments,
  uploads,
  onCancelUpload,
  onRemove,
}: {
  attachments: string[];
  uploads: ComposeUploadProgress[];
  onCancelUpload: (id: string) => void;
  onRemove: (path: string) => void;
}) {
  if (attachments.length === 0 && uploads.length === 0) {
    return <div className="text-2xs text-muted-foreground">No attachments</div>;
  }
  return (
    <div
      aria-live="polite"
      className="flex max-h-28 flex-1 flex-wrap gap-1.5 overflow-y-auto [@media(max-height:600px)]:flex-nowrap [@media(max-height:600px)]:overflow-x-auto [@media(max-height:600px)]:*:shrink-0"
    >
      {uploads.map((upload) => (
        <Badge
          key={upload.id}
          variant="outline"
          className="max-w-full bg-background py-0.5 pl-2 pr-0.5 text-muted-foreground"
        >
          <Loader2 className="size-3 animate-spin" />
          <span className="max-w-[220px] truncate" title={upload.name}>
            {upload.name}
          </span>
          <span className="text-2xs">uploading…</span>
          <button
            type="button"
            className="inline-flex h-6 w-6 min-h-6 min-w-6 shrink-0 items-center justify-center rounded-sm text-muted-foreground hover:bg-muted/60 hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
            onClick={() => onCancelUpload(upload.id)}
            aria-label={`Stop uploading ${upload.name}`}
          >
            <X className="size-3" />
          </button>
        </Badge>
      ))}
      {attachments.map((path) => (
        <Badge
          key={path}
          variant="outline"
          className="max-w-full bg-background py-0.5 pl-2 pr-0.5 text-foreground"
        >
          <Paperclip className="size-3 text-muted-foreground" />
          <span className="max-w-[220px] truncate" title={path}>
            {basename(path)}
          </span>
          <button
            type="button"
            className="inline-flex h-6 w-6 min-h-6 min-w-6 shrink-0 items-center justify-center rounded-sm text-muted-foreground hover:bg-muted/60 hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
            onClick={() => onRemove(path)}
            aria-label={`Remove ${basename(path)}`}
          >
            <X className="size-3" />
          </button>
        </Badge>
      ))}
    </div>
  );
}

function DiscardConfirmDialog({
  saved,
  recovery,
  open,
  onOpenChange,
  discarding,
  onConfirm,
  onKept,
}: {
  saved: boolean;
  recovery: boolean;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  discarding: boolean;
  onConfirm: () => void;
  onKept: () => void;
}) {
  const kept = useRef(false);
  const changeOpen = (next: boolean) => {
    kept.current = !next;
    onOpenChange(next);
  };
  return (
    <AlertDialog open={open} onOpenChange={changeOpen}>
      <AlertDialogContent
        onCloseAutoFocus={(event) => {
          if (!kept.current) return;
          kept.current = false;
          event.preventDefault();
          onKept();
        }}
        onKeyDown={(event) => {
          if (discarding || event.ctrlKey || event.metaKey || event.altKey) return;
          if (pressedOverlayKey(event, "overlay.yes")) {
            event.preventDefault();
            onConfirm();
          } else if (pressedOverlayKey(event, "overlay.no")) {
            event.preventDefault();
            changeOpen(false);
          }
        }}
      >
        <AlertDialogHeader>
          <AlertDialogTitle>Discard draft?</AlertDialogTitle>
          <AlertDialogDescription>
            {recovery
              ? "This deletes only the newer text and attachments that this computer kept. The saved draft stays."
              : saved
                ? "This deletes the draft and its attachments, here and in your mail account."
                : "This deletes the message and its attachments."}
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel variant="outline" disabled={discarding}>
            Cancel
          </AlertDialogCancel>
          <AlertDialogAction
            variant="destructive"
            disabled={discarding}
            onClick={(event) => {
              event.preventDefault();
              onConfirm();
            }}
          >
            {discarding ? (
              <Loader2 className="size-3 animate-spin" />
            ) : (
              <Trash2 className="size-3" />
            )}
            Discard draft
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

function hasFiles(dataTransfer: DataTransfer): boolean {
  return Array.from(dataTransfer.types).includes("Files");
}

function basename(path: string): string {
  const parts = path.split(/[\\/]/);
  for (let index = parts.length - 1; index >= 0; index -= 1) {
    const part = parts[index];
    if (part) return part;
  }
  return path;
}

function isUndoChord(event: KeyboardEvent<HTMLElement>): boolean {
  return (
    (event.metaKey || event.ctrlKey) &&
    !event.shiftKey &&
    !event.altKey &&
    event.key.toLowerCase() === "z"
  );
}
