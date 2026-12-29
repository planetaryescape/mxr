---
title: Sound, key hints and touch
description: Turn on sounds, learn keys from hints, and swipe rows on a touch screen.
---

Turn on the optional sounds, pick up keys from the hints the web app shows,
and swipe rows on a touch screen. None of these asks for anything, and none
keeps score.

## Low tide

When you clear the desk, the web app draws a small shore that settles and
goes still, with one line: **Low tide. Nobody's waiting on you.** The next
promise you made follows it, if one is open.

- It shows once per clearing: the first time you see the desk empty after it
  had work in it, whether you cleared it here, in the TUI or from the CLI.
  Coming back to a desk that was already clear shows the plain empty state.
  "Once per clearing" is remembered in this browser only.
- Finishing a focus session with everyone answered shows the same scene
  ("Low tide. That's everyone.").
- Notices or the reply queue shows a smaller version.
- Now (when it has no items), Messages (when nobody is waiting on you), Todos
  (when nothing is due today or earlier), Notices (when the digest is let go)
  and Newsletters (when nothing is left in its edition) show the small version
  too, once per mode per day. Records has none. With **Reduced** motion you
  get the words and no scene.
- To make it a still picture, set **Settings > Appearance > Motion** to
  **Reduced**. The default, **Match my device**, follows your system's
  reduced-motion setting.

The TUI has no animation. It says **Low tide. Nobody's waiting on you.** in
the status bar and on the desk when the desk or the owed-replies list
clears, and Focus & reply's last page says "Low tide. That's everyone you
write with." when you have answered everyone.

## Turn sound on

Sound is off until you turn it on. In the web app, open **Settings > Sound**
and switch on **Play a soft sound when I finish something**. The same page has
the volume slider, per-event sound pickers (**After sending**, **After
finishing or archiving**, and **After snoozing**), and play buttons to preview
each sound (including **When nothing is left**). From the command line:

```bash
mxr chimes status
```

```text
enabled=false
volume=0.35
new_mail=bell
sent=sent
archived=archive
trashed=thud
spam=alert
snoozed=pop
unsnoozed=glass
reminder=bell
error=alert
```

```bash
mxr chimes enable
mxr chimes set archived pop     # pick the sound for one event
mxr chimes test archived        # hear it
```

The web app, TUI and CLI share this one setting, so turning it on in one
place turns it on everywhere. The events and sounds are listed in the
[config reference](/reference/config/). Daemon-played TUI and CLI chimes run
through the `mxr-chime-player` companion binary, which ships in Homebrew and
release archives; if you install from source with Cargo, add it separately
(`cargo install --git https://github.com/planetaryescape/mxr --locked mxr-chime-player`).
See the [installation guide](/getting-started/install/) for Linux build headers.

| Event | Web app | TUI and CLI (played by the daemon) |
|---|---|---|
| Send | `sent` | `sent` |
| Finish a to-do, archive, or sweep | `archived`, once per action | `archived` |
| Snooze | `snoozed` | `snoozed` |
| Trash, spam, wake a snooze | none | `trashed`, `spam`, `unsnoozed` |
| Cleared desk | two soft notes rising | none |
| New mail, reminders, errors | none | `new_mail`, `reminder`, `error` |

The web app synthesises its sounds in the browser with Web Audio
(`AudioContext`), with no audio files: under a quarter of a second, soft, and
scaled by the volume. Audio unlocks on pointer or keyboard interaction (and
waits up to 150 ms to resume a suspended context). It never plays for moving
around or opening a thread, in a background tab, or for repeats of a held key.
When the web app acts, the daemon leaves the sound to the browser, so nothing
plays twice. If the browser refuses to start audio, nothing plays.

## Learn keys from hints

Every action with a key shows it in tooltips, menus, the command palette and
the keyboard help. The first time you run one from the palette or with a
toolbar or row button, a quiet hint names its key, for example **Archive. Next
time: e**. The TUI does the same from its palette.

- Each action's hint shows once on your profile, in whichever client you
  use first; mxr keeps that with the mode hints, so the other client doesn't
  repeat it.
- A key press never shows one.
- At most one hint every five minutes; one skipped for that shows next time.

The full list is in the [keybindings reference](/reference/keybindings/#web-app).

## Swipe rows on a touch screen

On a touch screen, swipe rows in any mail list: the desk, the inbox, folders,
labels, search results, the queues, and Notices. Newsletters has no swipe.

| Swipe | What it does |
|---|---|
| Short, right | Archive. On the desk: Done. On a Notices sender: preview a sweep of that sender. |
| Long, right | Move to Trash. Not on Waiting on rows. |
| Left | Snooze, with the time field. |

The colour and words under the row show what will happen from about 40 px,
and nothing happens until you let go. Trash needs the long throw: a fast
flick never trashes. Every swipe can be undone from its toast. The row only
moves once your finger is clearly going sideways, so vertical scrolling works
as usual. Mouse and trackpad users see none of this.
