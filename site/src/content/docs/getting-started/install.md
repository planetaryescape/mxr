---
title: Installation
description: Install the mxr CLI on macOS or Linux, or download the Mac app.
---

## Command line (macOS and Linux)

Install the CLI and terminal interface with Homebrew, the install script or a release archive. For the desktop client, [download the Mac app](#mac-app).

### CLI and TUI requirements

- macOS on Apple silicon or Intel (`x86_64`), or Linux `x86_64` (Unix domain sockets required)
- On Linux, the D-Bus library `libdbus-1.so.3` ([how to install it](#linux-d-bus-library))
- A truecolor terminal (recommended for the TUI)
- `$EDITOR` set to your preferred editor (optional, for composing mail in the TUI)

SQLite is bundled. Rust is only needed if you build from source.

### Homebrew (macOS / Linux)

Install the CLI:

```bash
brew install planetaryescape/mxr/mxr
```

Or install the Mac desktop app with Homebrew:

```bash
brew install --cask planetaryescape/mxr/mxr-desktop
```

Homebrew 5.1.15+ requires third-party taps to be trusted before it loads their formulae. If `brew install` or `brew upgrade` refuses with `untrusted tap planetaryescape/mxr`, trust it once:

```bash
brew trust planetaryescape/mxr
```

### Install script (macOS / Linux)

The script downloads the latest archive, checks its SHA-256 checksum and installs the CLI in `~/.local/bin`.

```bash
curl -fsSL https://raw.githubusercontent.com/planetaryescape/mxr/main/install.sh | bash
```

On macOS the script installs `mxr` and `mxr-mailmerge`. On Linux it also
installs `mxr-runtime`. Keep it beside `mxr` when you move or upgrade the CLI.
For notification sounds, install the Mac app, use Homebrew or copy
`mxr-chime-player` from the release archive.

To choose a release, pass its tag with `bash -s -- vX.Y.Z`. To choose a
directory, set `MXR_INSTALL_DIR` for the script.

```bash
mxr --version
```

### Linux: D-Bus library

mxr needs `libdbus-1.so.3` on Linux. Homebrew installs it for you. Most desktop
systems already have it, but servers and containers often do not. Without it, mxr
stops with `error while loading shared libraries: libdbus-1.so.3`. The install
script tells you when it is missing.

```bash
# Debian and Ubuntu
sudo apt-get update && sudo apt-get install -y libdbus-1-3

# Fedora and RHEL
sudo dnf install -y dbus-libs

# openSUSE
sudo zypper install -y libdbus-1-3

# Arch Linux
sudo pacman -S --needed dbus
```

### Pre-built binaries

Download from [GitHub Releases](https://github.com/planetaryescape/mxr/releases/latest):

- macOS Apple silicon (aarch64)
- macOS Intel (`x86_64`, without optional local ONNX semantic embeddings)
- Linux x86_64 (glibc 2.39+, built on Ubuntu 24.04)

Extract the archive into an empty directory. On Linux, keep `bin/mxr` and `bin/mxr-runtime` together. This lets search and count use a running daemon without loading the whole application. If you need a single file, use the standalone `mxr` at the root of the archive.

```bash
tar xzf mxr-v*.tar.gz
mkdir -p ~/.local/bin
if [ -f bin/mxr ]; then
  cp bin/mxr-runtime bin/mxr ~/.local/bin/
else
  cp mxr ~/.local/bin/
fi
cp mxr-chime-player mxr-mailmerge ~/.local/bin/
```

#### macOS Gatekeeper

Release builds for macOS (both the Mac app `.dmg` and the CLI archive) are signed with Developer ID and notarised when Apple credentials are configured in the release workflow. If macOS blocks an unsigned or local build, remove the quarantine attribute once:

```bash
xattr -d com.apple.quarantine ~/.local/bin/mxr
mxr --version
```

### Cargo (from source)

mxr is not published to crates.io. Install directly from the git repo:

```bash
# Latest main
cargo install --git https://github.com/planetaryescape/mxr --locked mxr

# A specific release tag (replace vX.Y.Z with the latest from the releases page)
cargo install --git https://github.com/planetaryescape/mxr --tag vX.Y.Z --locked mxr

# Optional: install notification chime player from source
cargo install --git https://github.com/planetaryescape/mxr --locked mxr-chime-player
```

Building from source requires Rust 1.98+ (see `Cargo.toml` for the current MSRV). On Debian/Ubuntu Linux glibc, building `mxr` also requires a C compiler and `make` (for jemalloc) plus `pkg-config`, `libssl-dev`, and `libdbus-1-dev` (and `libasound2-dev` when building `mxr-chime-player`); install the equivalent development packages on Fedora, RHEL, or Arch Linux.

### Verify CLI installation

```bash
mxr --version
mxr doctor --check
mxr --help
```

[Try the demo inbox without connecting an account →](/getting-started/quick-start/)

## Mac app

<div class="mxr-download-card">
  <p class="mxr-download-card-title">Download mxr for Mac</p>
  <p class="mxr-download-card-sub">Self-contained app with the full mxr mail engine built in. No Homebrew or Terminal required.</p>
  <div class="mxr-download-actions">
    <a class="mxr-download-btn-primary" href="https://github.com/planetaryescape/mxr/releases/latest/download/mxr-desktop-aarch64.dmg">Download for Apple silicon</a>
    <a class="mxr-download-btn-secondary" href="https://github.com/planetaryescape/mxr/releases/latest/download/mxr-desktop-x86_64.dmg">Download for Intel Mac</a>
  </div>
  <p class="mxr-download-meta">macOS 13 (Ventura) or later · Developer ID signed &amp; notarised · Silent automatic updates</p>
</div>

1. Open the downloaded `.dmg` file and drag `mxr` into your **Applications** folder.
2. Open **mxr** from Applications or Spotlight, then follow the on-screen steps to connect Gmail, Microsoft 365, Outlook.com, iCloud Mail, Fastmail, or another IMAP account.
3. Future releases download and install automatically in the background, or on demand from **mxr → Check for Updates…** in the menu bar. See the [Desktop app guide](/guides/desktop-app/) for details.

## Supported computers

- Mac with Apple silicon (M1, M2, M3, M4 or newer), macOS 13 (Ventura) or later — full Mac app, CLI, TUI, and optional local semantic search.
- Intel Mac (x86_64), macOS 13 (Ventura) or later — full Mac app, CLI, TUI, and fast lexical search (local ONNX semantic embeddings are Apple silicon / Linux only).
- Linux x86_64 — command line, TUI, and browser app.

Native Windows builds are not shipped yet. Contributors interested in adding a Windows backend can follow the platform strategy seams in `docs/contributing/windows-porting-seams.md`.

## Next

- [Gmail setup](/getting-started/gmail-setup/)
- [Outlook and Microsoft 365 setup](/getting-started/outlook-setup/)
- [iCloud Mail setup](/getting-started/icloud-setup/)
- [IMAP / SMTP setup](/getting-started/imap-smtp-setup/)
- [First sync](/getting-started/first-sync/)
