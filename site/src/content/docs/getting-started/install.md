---
title: Installation
description: Install the mxr Mac app without Terminal, or install the CLI on macOS and Linux.
---

## Supported computers

- Mac with Apple silicon (M1, M2, M3, M4 or newer), macOS 13 (Ventura) or later.
- Linux x86_64 (command line and browser app).

Windows and older Intel Macs are not supported yet.

## Mac app (recommended, no Terminal needed)

The Mac app includes the full mxr mail engine, so you do not need Homebrew or Terminal.

1. [Download mxr for Mac (.dmg)](https://github.com/planetaryescape/mxr/releases/latest/download/mxr-desktop-aarch64.dmg).
2. Open the downloaded `.dmg` file and drag `mxr` into your **Applications** folder.
3. Open **mxr** from Applications or Spotlight, then follow the on-screen steps to connect Gmail, Microsoft 365, Outlook.com, iCloud Mail, Fastmail, or another IMAP account.

To check for updates later, open **mxr → Check for Updates…** in the menu bar. See the [Desktop app guide](/guides/desktop-app/) for details.

## Command line (macOS and Linux)

Use the command-line install if you want the `mxr` CLI, the terminal interface (TUI), or Linux support.

### CLI and TUI requirements

- macOS on Apple silicon or Linux x86_64 (Unix domain sockets required)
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

Download the latest release archive, check its SHA-256 checksum, and install `mxr` and `mxr-mailmerge` into `~/.local/bin`:

```bash
curl -fsSL https://raw.githubusercontent.com/planetaryescape/mxr/main/install.sh | bash
```

Pass a version tag as the first argument (`bash -s -- vX.Y.Z`) or set `MXR_INSTALL_DIR` to change the target directory. The script installs `mxr` and `mxr-mailmerge` without `mxr-chime-player`. If you want notification chimes, install the Mac app, use Homebrew, or copy `mxr-chime-player` from the release archive.

### Pre-built binaries

Download from [GitHub Releases](https://github.com/planetaryescape/mxr/releases/latest):

- macOS Apple silicon (aarch64)
- Linux x86_64 (glibc 2.39+, built on Ubuntu 24.04)

Each CLI release archive includes `mxr`, `mxr-chime-player`, and `mxr-mailmerge`. Extract and place them in your `$PATH`:

```bash
tar xzf mxr-v*.tar.gz
cp mxr mxr-chime-player mxr-mailmerge ~/.local/bin/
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

Building from source requires Rust 1.98+ (see `Cargo.toml` for the current MSRV). On Linux, building `mxr` requires `libdbus-1-dev` and `pkg-config`, and building `mxr-chime-player` also requires ALSA headers (`libasound2-dev`).

### Verify CLI installation

```bash
mxr --version
mxr doctor --check
mxr --help
```

## Next

- [Gmail setup](/getting-started/gmail-setup/)
- [Outlook and Microsoft 365 setup](/getting-started/outlook-setup/)
- [iCloud Mail setup](/getting-started/icloud-setup/)
- [IMAP / SMTP setup](/getting-started/imap-smtp-setup/)
- [First sync](/getting-started/first-sync/)
