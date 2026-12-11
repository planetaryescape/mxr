# mxr for Raycast

Nine Raycast commands over the local mxr daemon's HTTP bridge: Now, Inbox,
Messages, To Do, Updates, Reading, Archive, Copy Latest Code, and Sync Now.
User guide: `site/src/content/docs/guides/raycast.md`.

```bash
npm ci
npm run dev        # import into Raycast and rebuild on change
npm run build      # compile all commands into ~/.config/raycast/extensions/mxr
npm test           # run unit and component tests
npm run typecheck  # tsc against the bridge's generated types
npm run lint       # ray lint (manifest, icons, ESLint, Prettier)
```

Types come from `apps/web/src/api/generated.ts` (type-only import), so the
extension tracks the same OpenAPI contract as the web app across mode,
mailbox, search, thread, compose, and sync routes. Regenerate that file with
`npm run gen:types` in `apps/web` after changing bridge routes. Regenerate
`src/keymap.generated.json` with `UPDATE_KEYMAP=1 cargo test -p mxr-keymap`
after changing `crates/keymap/keymap.toml`.

The extension bundles `features/thread/textSegments.ts`,
`features/compose/assist/textRegion.ts`, and `features/compose/assist/proof.ts`
from `apps/web/src` so quote folding, reply text regions, and draft proofs match
the web app.

Lint keeps "mxr" lowercase in titles, which the title-case rule flags as
warnings.
