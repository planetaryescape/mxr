# Hosting, connecting and signing in need one clear path

Status: in progress. Decisions D312, D313 and D314 cover the first release.

One computer keeps the mail; other computers, phones and browsers use it. The commands worked, but a person needed about six of them to connect one computer, copied ids and ports by hand, and could not see or remove a signed-in browser. The contract stays in [remote hosting and clients](../blueprint/24-remote-hosting-and-clients.md).

## Done in the first release

- `mxr serve setup`, `link`, `approve`, `reject`, `devices` and `status` guide the host at a terminal. JSON output keeps its shape for scripts.
- `mxr connect` takes a bare host name, waits for approval and finishes by itself.
- Waiting, declined, expired, removed and unreachable have separate messages.
- Signed-in browsers and phones appear in `mxr serve devices` and can be removed.
- `mxr web key` prints the local sign-in key, and the sign-in page names the command.

## Still open

- The web **Devices & passkeys** page does not list signed-in browsers, removes a computer without a confirmation, and shows an empty list when loading fails.
- The hosted sign-in page does not name the host commands.
- `mxr web` on a connected computer prints a 64-character code to paste.
- An open tab of a removed browser shows loaded mail until the page reloads.
- The iOS app points to a settings page that does not exist.
- The iOS app keeps waiting after the host declines its request.
- `mxr web key` prints the key of the bridge that the daemon manages. A bridge started with `MXR_WEB_BRIDGE_TOKEN` uses that value instead, so the printed key does not work there.
- On macOS, when the sharing service does not start, mxr names a command that shows the state of the service but not its output, because launchd does not keep it.
