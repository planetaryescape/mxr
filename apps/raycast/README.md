# mxr for Raycast

Raycast uses the local mxr daemon’s HTTP bridge to open Now, Inbox,
Messages, To Do, Updates, Reading and Archive. You can also copy the
latest code or start a sync.
For setup and shortcuts, see the [Raycast guide](../../site/src/content/docs/guides/raycast.md).

Run these commands from `apps/raycast`. The tests use a stub bridge and
need no mailbox credentials. To run the extension, use Raycast on macOS
and point the **mxr data directory** preference at your demo profile.

```bash
npm ci
npm test
npm run typecheck
npm run lint
npm run build
```

Use `npm run dev` to import into Raycast and rebuild after each edit.

Types come from `apps/web/src/api/generated.ts` (type-only import), so the
extension tracks the same OpenAPI contract as the web app across mode,
mailbox, search, thread, compose, and sync routes. Regenerate that file with
`npm --prefix ../web run gen:types` from `apps/raycast` after changing bridge routes.
Regenerate `src/keymap.generated.json` with `UPDATE_KEYMAP=1 cargo test -p mxr-keymap`
from the repo root after changing `crates/keymap/keymap.toml`.

The extension bundles `features/thread/textSegments.ts`,
`features/compose/assist/textRegion.ts`, and `features/compose/assist/proof.ts`
from `apps/web/src` so quote folding, reply text regions, and draft proofs match
the web app.

Lint keeps "mxr" lowercase in titles, which the title-case rule flags as
warnings.
