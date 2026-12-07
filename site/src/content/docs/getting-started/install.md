---
title: Installation
description: How to install and verify mxr.
---

## Requirements

- macOS or Linux (Unix domain sockets required)
- A truecolor terminal (recommended)
- `$EDITOR` set to your preferred editor (vim, neovim, helix, etc.)

SQLite is bundled, no separate install needed. Rust is only needed if building from source.

## Homebrew (macOS / Linux)

```bash
brew install planetaryescape/mxr/mxr
```

Equivalent to `brew tap planetaryescape/mxr && brew install mxr` if you prefer to tap explicitly.

Homebrew 5.1.15+ requires third-party taps to be trusted before it will load their formulae. If `brew install` or `brew upgrade` refuses with `untrusted tap planetaryescape/mxr`, trust it once:

```bash
brew trust planetaryescape/mxr
```

(Or trust just this formula with `brew trust --formula planetaryescape/mxr/mxr`.)

For the macOS desktop app (`mxr-desktop`), see the [Desktop app guide](/guides/desktop-app/).

## Install script (macOS / Linux)

Download the latest release archive, check its SHA-256 checksum, and install `mxr` and `mxr-mailmerge` into `~/.local/bin`:

```bash
curl -fsSL https://raw.githubusercontent.com/planetaryescape/mxr/main/install.sh | bash
```

Pass a version tag as the first argument (`bash -s -- vX.Y.Z`) or set `MXR_INSTALL_DIR` to change the target directory. The script currently installs `mxr` and `mxr-mailmerge` without `mxr-chime-player`. If you want notification chimes, install via Homebrew or copy `mxr-chime-player` from the release archive below.

## Pre-built binaries

Download from [GitHub Releases](https://github.com/planetaryescape/mxr/releases/latest):

- macOS Apple Silicon (aarch64)
- Linux x86_64 (glibc 2.39+, built on Ubuntu 24.04)

Each release archive includes `mxr` plus its companion binaries `mxr-chime-player` and `mxr-mailmerge`. Extract and place them in your `$PATH`:

```bash
tar xzf mxr-v*.tar.gz
cp mxr mxr-chime-player mxr-mailmerge ~/.local/bin/  # or /usr/local/bin
```

### macOS Gatekeeper

Release builds for macOS are signed with Developer ID and notarized when Apple signing credentials are configured in the release workflow. If macOS blocks an unsigned, unnotarized, or local build, remove the quarantine attribute once:

```bash
xattr -d com.apple.quarantine ~/.local/bin/mxr
mxr --version
```

## Cargo (from source)

mxr is not published to crates.io. Install directly from the git repo:

```bash
# Latest main
cargo install --git https://github.com/planetaryescape/mxr --locked mxr

# A specific release tag (replace vX.Y.Z with the latest from the releases page)
cargo install --git https://github.com/planetaryescape/mxr --tag vX.Y.Z --locked mxr

# Or clone and install locally
git clone https://github.com/planetaryescape/mxr
cd mxr
cargo install --path . --locked

# Optional: install notification chime player from source
cargo install --git https://github.com/planetaryescape/mxr --locked mxr-chime-player
# Or from a local clone:
cargo install --path crates/chime-player --locked
```

Building from source requires Rust 1.98+ (see `Cargo.toml` for the current MSRV). On Linux, building `mxr` requires `libdbus-1-dev` and `pkg-config`, and building `mxr-chime-player` also requires ALSA headers (`libasound2-dev`).

## Verify installation

```bash
mxr --version
mxr doctor --check
mxr --help
```

## Next

- [Gmail setup](/getting-started/gmail-setup/) for Gmail accounts
- [IMAP / SMTP setup](/getting-started/imap-smtp-setup/) for any other provider
- [First sync](/getting-started/first-sync/)
