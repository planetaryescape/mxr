---
title: Email To-Dos (Blood)
description: A compact native macOS, Linux, Windows and WebAssembly client for your email to-dos and important mail, built with Blood on top of mxr.
---

Email To-Dos is a focused client built with [Blood](https://blood-lang.org/) on top of your local or paired `mxr` mailbox. One shared UI compiles to a ~2.1 MB native GPU desktop app and a zero-import WebAssembly web app (~485 KB gzipped).

It focuses on two daily jobs: clearing the to-dos `mxr` extracts from your mail, and triaging important emails without opening a full inbox.

![Email To-Dos built with Blood showing an energy bill with auto-extracted payment details and PDF provenance](/apps/email-todos-blood.webp)

## What it includes

- **One codebase for native and web.** Shared UI and state live under `clients/blood-todos/shared/` with thin native and browser hosts.
- **Floating Quick Launcher with a custom shortcut.** Open a compact floating launcher over your work to tick off or snooze items and dismiss with `Esc`. Record your own global shortcut in **Settings** (`⌘,` on macOS, `Ctrl+,` on Linux and Windows).
- **Payment details with provenance.** Selecting a bill or payment to-do extracts the payee, bank details, reference and amount with source quotes and a verification check before you pay.
- **Original email and attachments.** Read the source email beside the to-do in Clean, Plain or HTML mode (`F` cycles modes, `⇧F` opens HTML in your browser, `⇧O` opens attachments).
- **Full Neovim keyboard navigation.** Move with `H`, `J`, `K`, `L`, scroll details or email with `Ctrl+D` and `Ctrl+U`, mark done with `E`, set deadlines with `⇧D` and snooze in one key (`V` evening, `M` tomorrow, `D` in 3 days, `W` next week, `B` custom).
- **Inline diagnostics.** If `mxr` is stopped or unreachable, the error screen identifies the cause and runs allowlisted recovery commands such as `mxr status` or `mxr restart` inline.

## Platform support

| Platform | Binary / Runtime | Global launcher shortcut | Config location |
| --- | --- | --- | --- |
| **macOS** (Apple Silicon) | `dist/Email To-Dos.app` (~2.1 MB release binary) | Customisable global shortcut (Carbon), native unified titlebar, trackpad haptics | `~/Library/Application Support/Email To-Dos/` |
| **Windows** (x86_64) | Prebuilt `email-todos-windows-x86_64.zip` (standalone `email-todos.exe`, Direct3D 12 + DirectWrite, zero extra DLLs) | Customisable global shortcut (`RegisterHotKey`), native clipboard | `%APPDATA%\Email To-Dos\` |
| **Linux** (x86_64) | Prebuilt `email-todos-linux-x86_64.tar.gz` (bundles `libwgpu_native.so`) | In-app launcher shortcut (global hotkeys pending in Blood Linux host) | `$XDG_CONFIG_HOME/email-todos/` |
| **Web** | `dist/web/surface.wasm` (~485 KB gzip, 0 Wasm imports) | In-app launcher shortcut, `localStorage` preferences | Browser `localStorage` |

## Install

If you already use mxr, open **Settings → Apps** and select **Install** next to
Email To-Dos. This works on Macs with Apple silicon and on Linux x86_64. In a
terminal, run `mxr apps install email-todos`.

### macOS installer (.dmg)

Download [email-todos-macos-arm64.dmg](https://github.com/planetaryescape/mxr/releases/latest/download/email-todos-macos-arm64.dmg), open it, and drag **Email To-Dos** into **Applications**.

### Install script (macOS and Linux)

```bash
curl -fsSL https://mxr.sh/install-email-todos.sh | bash
```

The script downloads the prebuilt `.dmg` on Apple Silicon macOS or the prebuilt `email-todos-v<version>-linux-x86_64.tar.gz` archive on Linux x86_64 and verifies its SHA-256 checksum. On macOS it installs `Email To-Dos.app` into `/Applications`; on Linux it installs `email-todos` and its bundled `libwgpu_native.so` under `~/.local/lib/email-todos/` with a symlink at `~/.local/bin/email-todos`. When no prebuilt archive exists for your architecture, it falls back to building locally with Blood `0.0.22`.

### Windows archive (x86_64)

Download [email-todos-windows-x86_64.zip](https://github.com/planetaryescape/mxr/releases/latest/download/email-todos-windows-x86_64.zip), unpack `email-todos.exe`, and launch it directly. It links only standard Windows system libraries (Direct3D 12, DirectWrite, and Schannel TLS) and runs on Windows 11 x86_64 and ARM64.

### Linux archive (x86_64)

Download [email-todos-linux-x86_64.tar.gz](https://github.com/planetaryescape/mxr/releases/latest/download/email-todos-linux-x86_64.tar.gz), unpack `email-todos` and `libwgpu_native.so` into the same directory, and run `./email-todos`. It requires Wayland or X11 with Vulkan plus standard system libraries (`wayland-client`, `xkbcommon`, `harfbuzz`, `fontconfig`, `freetype`, `libssl`).

### Requirements

- The [Mac app](/guides/desktop-app/) or the [mxr CLI](/getting-started/install/), connected to a local or paired mailbox.
- [Blood](https://blood-lang.org/) `0.0.22` on your `PATH` (when building locally from source).
- Node.js 24 (only for the local browser WebAssembly host).

### Build manually from a local clone

```bash
cd clients/blood-todos
./build.sh --release
```

On macOS this produces `clients/blood-todos/dist/Email To-Dos.app` and `clients/blood-todos/dist/web/surface.wasm`. On Linux or Windows it writes the native executable to `clients/blood-todos/dist/`.

### Launch the native app

On macOS (after running the installer):

```bash
open "/Applications/Email To-Dos.app"
```

On Linux:

```bash
email-todos
```

### Run the WebAssembly build locally

```bash
node clients/blood-todos/web-host/server.mjs
```

Open `http://127.0.0.1:4173` in your browser. The local server binds to loopback only and forwards actions to your configured `mxr` binary. It looks for `mxr` in the Homebrew folders and on your `PATH`, not inside the Mac app. If you have only the Mac app, start it like this:

```bash
MXR_BIN=/Applications/mxr.app/Contents/MacOS/mxr-engine node clients/blood-todos/web-host/server.mjs
```

## Configure Settings and Quick Launcher

Press `⌘,` on macOS (`Ctrl+,` on Linux and Windows) or select **Settings** in the sidebar footer to open the two-pane Settings Studio.

![Email To-Dos Settings Studio showing Dark and Light theme previews and layout options](/apps/email-todos-settings.webp)

1. Under **Appearance**, switch between Dark and Light themes or toggle the left navigation sidebar.
2. Under **Quick Launcher**, select **Record shortcut** and press a combination with `Cmd`, `Opt`, or `Ctrl` plus `A–Z`, `0–9`, or `Space`, or choose a preset (`Hyper + T`, `⌥ Space`, `⇧ ⌘ Space`, `⇧ ⌘ T`).
3. Under **Sound & Haptics** and **Connection**, preview completion chimes, toggle Mac trackpad haptics, or refresh directly from `mxr`.

## Key shortcuts

| Key | Action |
| --- | --- |
| `J` / `K` or `↑` / `↓` | Move to the next or previous item |
| `H` / `L` or `←` / `→` | Switch between Details and Email panes |
| `Ctrl+D` / `Ctrl+U` | Scroll the active Details or Email pane |
| `E` | Mark to-do done (or archive on Important mail) |
| `⇧D` | Add or edit deadline |
| `V` / `M` / `D` / `W` / `B` | Snooze: evening, tomorrow, +3 days, next week, custom |
| `F` / `⇧F` | Cycle Clean, Plain and HTML email views / Open HTML in browser |
| `⇧O` | Open the email attachment |
| `⌘,` / `Ctrl+,` | Open Settings |
| `⌘K` / `Ctrl+K` | Open Command palette |
| `?` | Show all keyboard shortcuts |
