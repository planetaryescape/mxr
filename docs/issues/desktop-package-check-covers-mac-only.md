# The desktop package check covers the Mac only

Status: open

`zbus` before 6.9.0 has a vulnerability (RUSTSEC-2026-0724). A bad message can cut a program off from D-Bus, the message system of a Linux desktop. `clients/desktop/src-tauri/Cargo.lock` holds `zbus` 5.19.0, because `tauri-plugin-opener` and `tauri-plugin-single-instance` ask for version 5. No release of these two plugins accepts version 6.

We ship the desktop app for the Mac only, and a Mac build does not contain `zbus`. So `.github/workflows/desktop.yml` checks the packages of the two Mac targets. It no longer reports faults in packages that only Linux or Windows would use.

## Done when

- Both plugins accept `zbus` 6.9.0 or later, and `Cargo.lock` uses it.
- `desktop.yml` checks all targets again. Do this before a desktop app for Linux or Windows.
