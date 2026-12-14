# Working on mxr

mxr syncs existing email accounts into a local mailbox. A shared daemon
lets scripts, agents and apps use the same mail without each client
implementing provider sync. Start with the [project README](../README.md)
for setup, [agent instructions](../AGENTS.md) for development rules and
the [architecture map](../ARCHITECTURE.md) for code ownership.

## Find the current contract

| If you need to… | Start here |
|---|---|
| Try a workflow with sample mail | [Quick start](../site/src/content/docs/getting-started/quick-start.md) |
| Add a script or client | [Automation contract](../site/src/content/docs/guides/automation-contract.md), [HTTP bridge](../site/src/content/docs/reference/bridge.md) and [daemon requests](../crates/protocol/src/lib.rs) |
| Give an agent access | [Agent quick start](../site/src/content/docs/getting-started/agent-quick-start.md), [CLI skill](../packaging/agent-skill/mxr/SKILL.md) and [MCP tools](../site/src/content/docs/reference/mcp.md) |
| Understand the mail views | [Now and the five modes](../site/src/content/docs/guides/your-day.md) |
| Add a provider or transport | [Provider traits](../crates/core/src/provider.rs) and [transport adapters](./transport-adapters/README.md) |
| Change a public guide | [Writing docs](./guides/writing-docs.md) and [contributor checks](../CONTRIBUTING.md) |

Public guides live in [the site source](../site/src/content/docs/) and appear
on [mxr.sh](https://mxr.sh). For flags in an installed version, use
`mxr COMMAND --help`. Edit [the examples](../site/scripts/cli-reference-examples.json) or
[the generator](../site/scripts/generate-cli-reference.mjs) to change generated examples. Regeneration overwrites edits to [generated CLI pages](../site/src/content/docs/reference/cli/).

## Find design decisions and historical evidence

Check the code, tests and manifests at the revision you are working on.
A proposal describes intent. A dated test report records what ran at that revision.
For the reasons behind a design, read the [decision log](./blueprint/15-decision-log.md).

| Area | Path | Purpose |
|---|---|---|
| Blueprint | [blueprint/README.md](./blueprint/README.md) | Requirements, design history and decisions. |
| Email modes | [blueprint/22-email-modes.md](./blueprint/22-email-modes.md) | The product model: email as five apps (Messages, Todos, Notices, Newsletters, Records), Now, handoff, model tiers, and the phases that build it. |
| Research | [research/](./research/) | Evidence behind the modes ([email-modes/](./research/email-modes/)) and the model-fit review ([model-fit.md](./research/model-fit.md)). |
| Local view performance | [mail-view-performance-2026-10-26.md](./research/mail-view-performance-2026-10-26.md) | Real-mailbox latency findings and a read-only benchmark. |
| Docs inventory | [site-modes-inventory.md](./site-modes-inventory.md) | Every site page and repo doc sorted by when the modes change it. |
| Agent context audit | [audits/agent-context/report.md](./audits/agent-context/report.md) | Blinded ablation results, file inventory, and CI rule conversions for repo instructions and skills. |
| Calendar email | [calendar-email/README.md](./calendar-email/README.md) | Meeting invitations, design notes and implementation history. |
| Implementation journey | [implementation-journey.md](./implementation-journey.md) | Historical phased delivery, superseded plans, bridge/semantic context, future reauth + distro packaging. |
| Web app | [web-app.md](./web-app.md) | Maintainer notes and implemented behavior for `apps/web/`. |
| Vision | [vision.md](./vision.md) | Where the product thesis now lives, plus maintainer notes for the completed delight-plan work. |
| Reference | [reference/](./reference/) | Rust, email standards, tokio, test-quality audits. |
| Articles | [articles/](./articles/) | Essays. |
| Guides | [guides/](./guides/) | Contributor-facing how-tos (e.g. HTTP bridge internals, [writing docs](./guides/writing-docs.md)). User-facing guides live in `site/`. |
