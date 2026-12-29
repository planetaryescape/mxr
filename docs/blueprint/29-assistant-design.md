# 29. The assistant as the copy desk

Status: Built (v0.6.x, W7a #494, W7b #500, A1 #551; current through `v0.6.410`). Source baseline: `origin/main` at `ec94e1f19`. Proposal of 2026-10-16; chip radii later moved from 3px to 6px under D206 and fonts/palette follow D271.

How the assistant ([25](25-assistant.md), D122) should look and feel, in the terms of [26](26-web-design-concept.md). The behaviour stays as 25 specifies: the daemon runs the turn, the gate enforces approval, `ask_user` asks, history is append-only. This chapter replaces its presentation. Decision: D135, with D136 for model text.

## What it is to the person

The assistant is for the work that's tedious by hand: analysis ("who am I waiting on?") and bulk changes ("archive every shipping notice older than a month"). BK asked for it as "a way for the user to talk to the email inbox if they don't want to do things manually" (2026-10-15). What it should feel like is a capable colleague at the copy desk across the room: it goes and finds things, tells you plainly what it found with the actual emails in hand, and brings you changes to sign. It never surprises you, and it never shows you its plumbing.

What went wrong in the first version, in BK's words: "this is not a good ui" (an opened step showing `{}` and minified JSON), "you tools return json internally I kno but in the agent interface we can surely make it look nice", and "would be nice if when it replies it gives me links that I can click and it takes me there" (2026-10-15). The readout and links fixed the worst of it (v0.6.105). What remains is that it still looks like a generic chat app grafted onto mxr: right-aligned bubbles, a robot icon, underlined links in a wall of prose, a lone "Thinking" spinner at the bottom, and steps labelled with the model's own odd phrasing ("Done to find the top 3 email threads that require a reply from me").

## The concept here

The copy desk is the one place the app spends its novelty budget (Dia's rule: novelty in one place, the rest plain). Three voices make it:

- **The wire** (mono, meta, `--text-2`): what the desk is doing and did. One line per step, verb, target and result, like a wire service log. It is the TUI's natural form too.
- **The copy** (reading voice): the answer, set like the reader, with the emails and people it names drawn as the app's own objects.
- **The proof** (the overlay surface): a change set out for signature, listing exactly what it touches.

Your own messages are quoted, not bubbled: Body in `--text-1`, with the 2px `--text-1` left rule DESIGN.md already uses for agent prompts on the site (§03 "Agent transcripts"), aligned with everything else.

## Anatomy

```
┌─ assistant (400, resizable 320–720) ─────────────────────────────┐
│ ◎ Shipping notices · trusted ▾               ⟲ history  ✎  ✕    │  room, Body
├──────────────────────────────────────────────────────────────────┤
│ ┃ Archive the shipping notices older than a month               │  your words, quoted
│                                                                  │
│ ▸ 3 steps · 14 found · 1 change waiting                          │  folded wire, meta
│                                                                  │
│ I found 14 shipping notices from before 16 September, from       │  the copy, reading voice
│ (◇) Amazon, (◇) DHL and (◇) Royal Mail. None has a delivery     │  ◇ = sender chips
│ problem or a refund in it.                                       │
│                                                                  │
│ ┌─ Archive 14 emails ───────────────────────────── proof ──────┐│  overlay surface
│ │ Older than a month, nothing pending.                          ││  the reason, in words
│ │ (A) Amazon        Your order has shipped           12 Sep    ││  rows, the shared Row
│ │ (D) DHL           Delivery scheduled               9 Sep     ││
│ │ (R) Royal Mail    Your parcel is on its way        2 Sep     ││
│ │ and 11 more                                             ›     ││
│ │                     n send back with a note   [ Archive  y ] ││  one primary
│ └───────────────────────────────────────────────────────────────┘│
├──────────────────────────────────────────────────────────────────┤
│ ◌ Archiving 14 emails…                              4s   ■ stop │  live line (while running)
│ ┌──────────────────────────────────────────────────────────────┐ │
│ │ Ask about your mail, or say what to do                       │ │  composer
│ │ gemma4 · runs on this machine                         ↵      │ │  meta
│ └──────────────────────────────────────────────────────────────┘ │
└──────────────────────────────────────────────────────────────────┘
```

The eye lands on the answer, or on the proof when one is waiting. The wire folds to one line once a turn ends. The header is the room colour with the conversation's title in Body and its trust state written out ("trusted"), not just shown as a shield icon. The robot icon goes; the assistant's glyph is a quiet `◎`-style lucide mark (`CircleDot`), the same in the top bar, the header and toasts.

## Steps are wire lines

Each step is one line of meta in two tenses, with no tool names, ids or JSON (D135):

```
◌ Searching your mail for "shipped" before 16 Sep           running, --text-2, crossfades
✓ Searched your mail: 14 found                               done, --text-3
✕ Couldn't star 1 email: it was already moved                failed, --danger
◇ Waiting for you: archive 14 emails                         waiting, --cue
```

- **The daemon writes both tenses.** `AssistantItemData::ToolCall` gains `title: AssistantStepTitleData { running, done }`, built in the daemon from the tool and its arguments (`core/daemon/src/assistant/titles.rs`, beside `readout.rs`). For example, `mxr_search` with `query: "shipped"` becomes "Searching your mail for "shipped"" and then "Searched your mail: 14 found", with the count from the search result's own `total`. A title never claims more than the result confirms: a change reads "Ran: archive 3 emails", worded from the request, unless its tool is on a short verified list (mutations, to-do state changes, sync, archive submit, send, search) whose real result fields say what happened, and a result that is blocked, carries an error or reports nothing succeeded reads as failed in every state. The outcome shows in the step's readout. Values from mail or the model sit inside typographic quotes, clipped inside the quotes. The model's own reason stays, as the step's tooltip and its detail, but it is never the title. Small models write odd reasons, and the daemon's words are always right.
- **One source of words.** The change wording lives in the daemon only (`core/daemon/src/assistant/titles.rs`). The two client copies of `describe_change` are gone, so the web, the TUI and `mxr assistant show` say the same thing. A waiting change with no title reads "Change waiting for you", never a tool name.
- **Folding.** While a turn runs, steps show as wire lines under your message. When it ends they fold to one line: "3 steps · 14 found · 1 change waiting", or "· 1 failed" in `--danger`. Clicking the line, or pressing `e` in the TUI, opens them all, and every step opens to its readout (Found N, the rows, "and N more") with the raw call under "Details". On the web, "and N more" is a button that loads and shows every row the step's result lists. This is the research's main lesson from Cursor's forum: folds must always open, fully.
- **No tool icons per step.** The state glyph is the only mark.

## The live line replaces "Thinking"

While a turn runs, one line above the composer says what the desk is doing now, rewritten in place (Linear's ephemeral activity), with the elapsed seconds and Stop:

- `Thinking { step }` reads "Reading your request" on step 1, then "Deciding what to do next".
- `Calling { tool, reason }` reads the running title of the call ("Searching your mail for invoices").
- `Writing` reads "Writing the answer", while the answer itself streams into place above.
- `Summarizing` reads "Making room: summarising earlier messages".

The protocol's `Calling` gains the `title` field so clients don't rebuild it. When a turn has been on one step for over 20 seconds, the line adds the model ("gemma4 is slow on this; 24s"), because a local model that takes 28 seconds otherwise looks stuck (the audit's `21c-assistant-thinking`).

## The copy draws the app's own objects

Replies keep their markdown, but references render as mxr objects (Linear draws an agent's links as its own issue and person chips):

- **Names are linked whatever the model writes.** A title a reply quotes exactly from a step's rows (a to-do, an email's subject, a person's name) becomes the same chip as an explicit link, so a model that writes plain prose still gets chips and rows. The daemon links only ids a tool returned. Quote marks the reply put round a linked title are dropped, since the chip already marks it.
- **Chips read as links:** the name and glyph in `--signal`, the colour of every other link in a reply, inside a `--rule` border, with a `--signal-soft` wash on hover. In body colour they read as quoted text.
- **A person** (`mxr:person/...`) is an inline chip: a 16px avatar and the name in Body, using the control chip radius (originally 3px, updated to 6px by D206). Click or `Enter` opens Messages on them, beside the assistant.
- **An email** (`mxr:thread/...`) is an inline chip with the mode glyph of where it lives and the subject. It opens in All Mail's reader, beside the assistant (v0.6.105's behaviour, new look).
- **Hover card** (web only, assistant panel only). An email chip, a person chip and a reply row's main link open a 320px card on pointer hover (400ms in, 200ms grace to move onto it) and on keyboard focus; `Esc` closes it, a click closes it and follows the link, and touch gets nothing. It is a controlled Radix Popover anchored to the link; one small state machine (`usePreviewOpen`) decides when it opens and closes, so a click, `Esc` or a press that ends elsewhere can never be undone by a stray timer. The link stays a plain `<a>`; the card has no buttons, since one that appears after a delay is unreliable by keyboard and touch. It sits on the overlay surface, side left first (the panel is on the right edge) with 8px collision padding. It opens at once with what the chip knows (subject or name) and fills in with no spinner, loading nothing until open (60s stale). An email's card: subject (Body, semibold, two lines), sender name and address (Meta), the date as `formatReceived` plus "N messages" (Meta, `--text-2`), the snippet (Body, `--text-2`, three lines), then the modes that hold it as glyph and name, a paperclip and the unread count. The data is `GetThreadPreviews` (up to 100 threads, no bodies; `POST /api/v1/mail/threads/previews`, `mxr thread-preview`, IPC protocol 21), and the modes come from the membership lookup the reply already made. A person's card reuses the Messages page: avatar and name (Heading), the header and relationship lines (Meta) and a "Your turn" mark. Mail and model text is only ever set as text.
- **A list** in a reply that names three or more emails or people is drawn from the step readout, not the prose: the shared `Row` in compact rhythm, under the sentence that introduces it. An email row is a compact card in the unchanged 44px: the sender's avatar, the subject (semibold while unread), `Sender · snippet` under it, and in the trail a paperclip when it has an attachment, the glyph of the mode that holds it and the compact time. The fields (`sender`, `snippet`, `at`, `attachment`, `unread` on `AssistantReadoutRowData`) are additive and only filled where the tool's result has them; a row from an older daemon has only `detail` and draws as before. A person's row shows its time and unread mark. The prose doesn't need to repeat what the rows show. The prompt asks the model to introduce lists in one sentence and let the app show the rows. The daemon attaches the readout rows the reply refers to (`AssistantItemData::Assistant` gains `rows: Vec<AssistantReadoutRowData>`, filled when the reply names two or more objects from one step's readout, by linking them or quoting their row titles exactly).
- **Model text is marked.** The answer's footer has the model mark: `model · local` (D136).

The underlined-link look ("API design discussion" in cyan underline mid-sentence) goes away.

## Proofs to sign

A change waiting for approval is a proof on the overlay surface:

- **The title** is the change in words, from the daemon ("Archive 14 emails", "Send a reply to Pat", "Move 3 senders to Reading").
- **The reason** is the model's one-line reason under it, in `--text-2`.
- **What it touches** is listed as rows: emails with sender, subject and date, a draft as its recipients, subject and body in the reading voice, and "and N more" opening the full list.
- **One Apply** (primary, with `y`). Below it, quiet: `n` "send back with a note", which opens a one-line field whose text goes to the model as the rejection reason (Claude Code's comment-on-No), and `x` "exact call", the raw tool and arguments under "Details".
- **Irreversible changes say so** in `--danger` meta above Apply: "Sends an email. Can't be undone." Trash, spam, rules and anything that reaches another service. The daemon writes the line (`warning` on the waiting approval, `irreversible_warning` in `core/daemon/src/assistant/view.rs`), so the web, the TUI (in the danger colour, last on the card, above the keys) and `mxr assistant show` carry the same words. The field is optional: a web app talking to an older daemon works the line out itself from the same rule.
- **When applied,** the proof collapses to its wire line ("✓ Archived 14 emails · Undo"), and the rows in the page beside fold away with the landing mark (D134). That's the moment the copy desk feels connected to the desk.

A proof covers exactly one stored call; the whole call is applied or sent back (D122: approving runs exactly the stored call). Dropping single items from a proof would need the daemon to accept a narrowed call; that is Q5 in [31](31-design-open-questions.md).

## Questions

An `ask_user` question is a card on the overlay surface. The question is in Heading, the options are rows with a radio or checkbox mark, their label in Body and description in `--text-2`, and keys `1`-`6`. "Something else" is a field in the same list, not a separate button, and Skip is quiet. A recommended option, when the model marks one, goes first with "recommended" in meta. Answered questions collapse into your quoted reply ("Newsletters and receipts"), so the transcript reads like a conversation.

## Failure is in the copy, not hidden in the wire

When steps before a reply failed and weren't redone, the reply ends with the failure note (v0.6.106, `failed_call_ids`), restyled: a `--danger` hairline on the leading edge and "These didn't happen, whatever the reply says:" followed by each failed step's done-tense title ("✕ Couldn't star 1 email: it was already moved"). A turn that fails outright shows one line in plain words with what to do ("The model stopped answering. Send your message again, or switch models in Settings › Language model"), never "LLM returned an empty completion".

## Trust is legible

A trusted conversation (D122's amendment) says so in the header ("trusted ▾"), and its steps that ran without asking carry "ran without asking" in their done title with Undo. The menu under "trusted" explains in one line what runs without asking and turns it off. Adobe's research: a mode that changes who is responsible must be visible.

## Empty, history and the composer

- **Empty:** no robot or illustration. A Heading, "Ask about your mail, or have it do the tedious part.", then three suggestions as quiet rows, with the current page's context first ("Summarise who's waiting in Messages" when Messages is open). The `⌘.` hint sits in the composer's meta.
- **History:** a list using the shared `Row`: the title, the last line in `--text-2`, the time, and a mark for conversations waiting on you. `D` deletes after the dry run, as now.
- **Composer:** Body in the input, with the model and where it runs in meta below; that mark is a menu button (D145). It lists the assistant's models in the panel's menu styling (the TrustMenu's): the label, then "on this machine" or "cloud" in `--text-3`, a check on the one in use, and a model that can't be used yet disabled with its reason ("Add an OpenAI key: mxr llm key set openai"). No sparkle or AI glyph (D141). Escape closes it. In the TUI, `M` in the pane opens the same list in place of the transcript. `↵` sends. While a turn runs, Stop lives in the live line above the composer, not in place of the send button, so the composer keeps one shape.

## Arriving and leaving

The panel slides in from the right (16px and a fade, 180ms, ease-out) when opened by click and appears at once when opened by `⌘.` (keyboard-triggered, D134). Reduced motion keeps only a 120ms fade. A reload with the panel open, and opening a panel that is already open, never animate. Below 1024px the drawer follows the same rules. Closing is instant. The page beside it narrows; it never overlays above 1024px. Its open state and conversation survive navigation and reloads (D122). Links open beside it.

## The TUI pane

The same grammar in the terminal, which suits it best:

```
┌ Shipping notices · trusted ─────────────────────────┐
│ ┃ Archive the shipping notices older than a month    │
│ ▸ 3 steps · 14 found · 1 change waiting              │
│ I found 14 shipping notices from before 16 Sep,      │
│ from Amazon [1], DHL [2] and Royal Mail [3].         │
│ ┌ PROOF ───────────────────────────────────────────┐ │
│ │ Archive 14 emails                                 │ │
│ │ Older than a month, nothing pending.              │ │
│ │ • Your order has shipped  Amazon                  │ │
│ │ • Delivery scheduled  DHL                         │ │
│ │   and 12 more · a show all                        │ │
│ └───────────────────────────────────────────────────┘ │
│ ◌ Archiving 14 emails…                       4s       │
│ › _                                                   │
│ y approve · n reject · x exact call · i write instead │
└──────────────────────────────────────────────────────┘
```

Steps use the daemon's titles; links keep their numbers (v0.6.106); proofs list the rows; the live line replaces "Working…". The TUI's colours follow the three text tiers ([27](27-web-design-system.md#the-tui-follows-the-same-tiers)).

## Protocol and daemon changes this needs

| Change | Where | Why |
|---|---|---|
| `AssistantStepTitleData { running, done }` on `ToolCall`, and `title` on `AssistantProgressData::Calling` | `core/protocol/src/types/assistant.rs`, `core/daemon/src/assistant/titles.rs` (new), `view.rs` | Wire lines and the live line in the daemon's words. |
| `rows` on `AssistantItemData::Assistant` | `view.rs`, from the readouts the reply links | Lists drawn as the app's rows. |
| Change titles from the daemon (replacing both `describe_change` copies) | `titles.rs`; `Proof.tsx` and `assistant_pane.rs` read the field | One source of words. |
| `warning` on a waiting approval | `core/protocol/src/types/assistant.rs`, `view.rs`; read by `Proof.tsx` and `assistant_pane.rs` | One irreversible line for both clients. |
| A prompt line asking for one-sentence list introductions | `core/assistant/src/prompt.rs` | The prose stops duplicating the rows. |
| Plain-language turn errors | the daemon's turn error mapping | No raw "LLM returned an empty completion". |

Each is a field with a default, so old clients keep working. The OpenAPI spec, the insta snapshot and the generated web types are updated with it, as the repo requires.
