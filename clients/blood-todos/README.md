# Blood Email To-Dos

Email To-Dos builds a native macOS app and a browser app from one shared Blood UI package on top of `mxr todos` and `mxr now`, with optimistic mutations and full keyboard navigation.

## One shared Blood module powers both platforms

- [shared/](shared/) defines the to-do and important email state, JSON parsers, filtering, two-step dismiss confirmation, and `ui.View` layout.
- [native/](native/) wraps the shared UI with `ui.app.Runner` for a Metal macOS window and speaks direct daemon IPC through [mxr_sdk](../../sdks/blood/README.md) on a background task.
- [web/](web/) wraps the same shared UI with `ui.web.Surface` and compiles to WebAssembly with zero Wasm imports.
- [web-host/](web-host/) serves the compiled `surface.wasm` bundle with Blood's browser host and proxies to-do actions to the local `mxr` CLI over `127.0.0.1`.

## Prerequisites

- macOS 15 or newer on Apple Silicon with Xcode Command Line Tools 16.3 or newer.
- Blood `0.0.22` in `PATH` (`$HOME/.blood/bin`).
- LLD 23 (`wasm-ld` from `brew install lld`) for WebAssembly linking.
- A running local `mxr` daemon for the native macOS app, and an `mxr` CLI in `PATH` or at `/opt/homebrew/bin/mxr` for `web-host`.

## Build and run

Run the build script from this directory:

```sh
./build.sh
```

`./build.sh` builds the native app and the WebAssembly bundle. Pass `--no-web` to skip the wasm32 `todos_web` build when you only need the native app. `--no-dmg` skips packaging a macOS DMG.

Run the native macOS app:

```sh
open "dist/Email To-Dos.app"
```

Start the local web app:

```sh
node web-host/server.mjs
```

Open `http://127.0.0.1:4173` in a browser. Set `PORT` to change the port or `MXR_BIN` to point at a different `mxr` binary.

## Keyboard shortcuts

| Key | Action |
| --- | --- |
| `Hyper+T` (`Cmd+Ctrl+Opt+Shift+T`) | Open or hide the Raycast-style mini launcher from any macOS app |
| `Cmd+K` / `Ctrl+K` | Open the command palette |
| `?` | Show all keyboard shortcuts |
| `1` to `6` or `Cmd+1` to `Cmd+6` | Switch to-do band (Open, Now, Coming up, Later, Whenever, Done) |
| `I`, `7`, or `Cmd+7` | Switch to Important emails |
| `Option+Up` / `Option+Down` | Step to the previous or next sidebar item |
| `T` | Switch back to To-Dos |
| `[` | Show or hide the left sidebar |
| `J` / `K` or `Up` / `Down` | Move to the next or previous item |
| `H` / `L` or `Left` / `Right` | Switch between Details (`H`) and Email (`L`) in the to-do inspector |
| `G` / `Shift+G` or `Home` / `End` | Jump to the top or bottom of the list |
| `Ctrl+D` / `Ctrl+U` or `PageDown` / `PageUp` | Jump half a page down or up |
| `E` | Mark a to-do done (To-Dos) or archive an email (Important) |
| `Shift+E` | Mark read and archive an important email |
| `V` / `M` / `D` / `W` | Quick snooze: this evening, tomorrow, in 3 days, or next week |
| `B` | Open the custom snooze picker |
| `Shift+D` | Add or edit a to-do's deadline (presets or custom date) |
| `,` | Edit the selected to-do (title, due, amount, counterparty) |
| `X` | Open the correction chooser (Not a to-do, Not mine, Already done) |
| `A` | Create a to-do from the selected important email |
| `U` | Mark an important email read or unread |
| `S` | Star or unstar an important email |
| `#` or `Backspace` | Preview moving an important email to Trash |
| `O` or `Enter` | Read the email full screen |
| `Space` | Toggle Details / Email pane |
| `Z` or `Cmd+Z` | Undo the last to-do or email mutation |
| `/` or `Cmd+F` | Filter the current list |
| `R` or `Cmd+R` | Refresh from `mxr` |
| `Cmd+Shift+L` / `Cmd+Shift+M` | Toggle theme / Toggle sound |
| `Esc` | Close overlay, close reader, cancel, or clear the search |

Letter keys type normally while the search field has focus.

## Saved settings

The macOS app saves the theme and sound settings in `~/Library/Application Support/Email To-Dos/prefs.json`. The web app saves them in the browser and starts with the system theme.

## Browser host patches

Blood 0.0.22's browser host does not draw canvas strokes or wrap text. [web-host/patch-host.mjs](web-host/patch-host.mjs) adds both when `build.sh` copies the host files. The patch stops the build if the host code it expects has changed, so check it when you update Blood.
