# Develop the Raycast extension

Use macOS, Xcode 26.4 or later, Node.js 24 and npm. From the repo root, install the dependencies
for the extension and the web app.

```sh
npm --prefix clients/web ci
npm --prefix clients/raycast ci
npm --prefix clients/raycast test
npm --prefix clients/raycast run typecheck
npm --prefix clients/raycast run lint
```

The tests use a stub bridge. The type check generates the preference
types and builds the extension in `clients/raycast/dist`. Lint flags the
lowercase name “mxr” in titles.
On macOS, run `npm --prefix clients/raycast run dev` to import the commands and widgets
into Raycast and rebuild as you edit. [Use sample mail](README.md#try-it-with-sample-mail)
when testing. In **Manage Widgets**, check the cards with details hidden and
shown. From Root Search, pick the second conversation in **Your Turn** and
check that **Now** selects it. With the demo stopped, check that **Retry**
works after you restart it.

## Check the reply editor

Raycast builds [the Swift package](ReplyComposer/Package.swift) when it sees the `swift:` import. The helper receives the path to a one-use socket in a private directory. The extension sends the reply and selected message through that socket. Keep mail out of command arguments. The helper returns the edited body and the choice to send. The extension owns the draft, safety check and undo window.

Using sample mail, press **⌘R** in Inbox. Type a reply, press **Esc** and check the text in Raycast. Press **⌘⇧E** to resume. Try Reply All and check every address. Test the Raycast Form preference as well.

## Keep the clients in sync

The extension calls mxr through [`mxr-sdk`](../../sdks/typescript/README.md), linked from
`sdks/typescript`. The `dev`, `build`, `test` and `typecheck` scripts build the
package first. Put each call in `src/bridge/` and run it through `bridge()`, which
opens the selected mailbox with `connectMxr` and turns SDK errors into messages for people.
It shares the web app’s quote folding, reply text regions and draft proofs.
After a bridge change, regenerate the OpenAPI document and run
`npm --prefix clients/web run gen:types`. After a change to
`core/keymap/keymap.toml`, run `UPDATE_KEYMAP=1 cargo test -p mxr-keymap`
to refresh `src/keymap.generated.json`.

## Prepare a Store update

Raycast builds each extension on its own. The exporter copies the shared
code, rewrites imports to work inside the extension and depends on the
`mxr-sdk` version in this repo. Publish that version to npm first. Run it from the repo root with a new directory
outside the checkout.

```sh
node clients/raycast/scripts/export-store.mjs ../mxr-raycast
cd ../mxr-raycast
npm ci
npm run lint
npm run build -- -e dist -o ./dist
```

Tests and test dependencies stay in this repo. Compare the exported files with `extensions/mxr` in
[raycast/extensions](https://github.com/raycast/extensions).
Keep any changes made in the Store repo when updating the source here.
Test the distribution build in Raycast before submitting a
[Store update](https://developers.raycast.com/basics/publish-an-extension).
