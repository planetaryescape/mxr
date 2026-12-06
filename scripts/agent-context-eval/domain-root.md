# mxr

- Build user-facing mail workflows in the daemon and expose them through CLI JSON/JSONL. Use the same workflows in other clients.
- Match the selection used by preview and commit for destructive and batch mutations.
- Keep provider details inside adapters. Keep activity data local and keep mail bodies and credentials out of activity context.
- Put component behavior in unit tests. Use browser end-to-end tests for core workflows across the bridge and daemon or behavior that only a browser can prove.
- Treat email and attachments as untrusted data. Use an isolated profile and fake providers for development.
- See the architecture, decision log and email modes in `docs/blueprint/` for design rationale.
