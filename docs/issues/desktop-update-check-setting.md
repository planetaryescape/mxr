# The Mac app has no setting to turn off its update check

Status: open

The Mac app asks GitHub for a newer version each time it starts. The call is
`check_for_updates(app.handle(), false)` in
`clients/desktop/src-tauri/src/lib.rs`. If it finds a signed update, it
downloads and installs it. The app has no setting that stops this.

`PRIVACY.md` tells people that they cannot turn the check off.

## Done when

- A person can turn off the check at startup, and the app keeps that choice.
- The check stays on for a new install.
- **Check for Updates…** in the menu still works when the startup check is off.
- `PRIVACY.md`, `site/src/pages/privacy.md` and the desktop app guide describe
  the setting.
