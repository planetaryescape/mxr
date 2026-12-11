# mxr — Addendum: Documentation Site Infrastructure

> Amendment A010. This document defines the documentation site strategy, framework choice, and content structure.

---

## A010: Documentation Site Infrastructure

**Affects**: 13-open-source.md, 14-roadmap.md

**What was missing**: The blueprint mentions documentation but does not specify how docs are built, hosted, or structured for end users.

---

## Framework: Astro Starlight

**Chosen**: [Astro Starlight](https://starlight.astro.build/)

**Why Starlight**:

- Static site generation (SSG) — no runtime, no server, fast.
- Markdown-native — docs are plain `.md` files. No proprietary format.
- Built for documentation — sidebar navigation, search, versioning, dark mode out of the box.
- Astro ecosystem — components when needed, zero JS by default.
- Active maintenance and growing adoption (Astro is well-funded).

**Considered and rejected**:

- **mdBook**: Rust-native but limited. No sidebar customization, no component support, no built-in search worth using.
- **Docusaurus**: React-based, heavy. Overkill for a CLI tool's docs.
- **MkDocs / Material**: Python dependency. Good but Starlight is better for this use case.
- **VitePress**: Vue-based. Good but Starlight's doc-specific features are stronger.

---

## Current site structure

The site lives in the `site/` directory at the repo root.

```
site/
  astro.config.mjs
  package.json
  public/
    _headers
    hero-cast.js
    install-copy.js
    llms.txt
    openapi.json
    og.png
  scripts/
    generate-cli-reference.mjs
    dump-openapi-spec.sh
    validate-docs.mjs
    generate-llms-txt.mjs
    generate-social-images.mjs
  src/
    components/
      Head.astro
      Header.astro
      Footer.astro
      VideoGallery.astro
    layouts/
      legal.astro
    styles/
      custom.css
    content/
      docs/
        index.mdx
        getting-started/
          install.md
          quick-start.md
          agent-quick-start.md
          gmail-setup.md
          outlook-setup.md
          icloud-setup.md
          imap-smtp-setup.md
          first-sync.md
        guides/
          desktop-app.md
          mailbox.md
          triage-flow.md
          compose.md
          search.md
          rules.md
          web-app.md
          security-and-privacy.md
          for-agents.md
          ...
        reference/
          cli/
            *.md
          bridge.md
          mcp.md
          config.md
          keybindings.md
          json-output.md
          tui.md
          ...
    pages/
      404.astro
      reference/api-explorer.astro
      privacy.md
      terms.md
```

### Section purposes

Sidebar groups defined in `site/astro.config.mjs`:

| Group | Audience | Content |
|---|---|---|
| Start here | New users | Why mxr, install, desktop app, quick start, agent quick start, examples, videos, provider setup, first sync |
| Work with your mail | Daily users | Your day, Now, five email modes, Messages, focus and reply, To do, Updates, Reading, Archive, Marginalia, categories |
| Search, understand and automate | Active and power users | Search, semantic search, analytics, sender view, archive intelligence, agents, skill, recipes, rules, assistant, follow-ups |
| Write and organise | Daily users | Compose, linked drafts, crash-safe drafts, pre-send safety, snippets, mail merge, calendar invites, labels, triage, unsubscribe |
| Clients and accounts | Multi-client users | Web app, Raycast, accounts, sound and key hints, remote mailbox, hosted service, headless Linux |
| Control and maintain | Operators and evaluators | Security and privacy, automation contract, LLM features, activity log, backup and recovery, pairing authority, observability, troubleshooting |
| Build on mxr | Integrators and contributors | Architecture, adapter development, public Rust crates, model tracing, glossary |
| Reference | Power users and agents | Generated CLI pages, TUI, keybindings, desk and places, time phrases, config, JSON output, HTTP bridge, MCP server, API route inventory, bug reports, adapters, conformance |

---

## Deployment

**Host**: Cloudflare Pages (`mxr-mail` Direct Upload project, `source: null`,
production branch `main`). The site originally launched on Vercel; `site/vercel.json`
remains in the repo as historical config, and production now deploys from local
builds to Cloudflare Pages.

**Build and deploy**:

```bash
cd site
npm run build
npx wrangler pages deploy dist --project-name mxr-mail --branch main \
  --commit-hash "$(git rev-parse HEAD)" --commit-dirty=false
```

Run `wrangler pages deploy` from inside `site/` (where `site/package.json` lives)
so Wrangler does not walk up to a parent `package.json` and create `~/.wrangler/tmp`.
Cloudflare's `cf` CLI (v1.0.0-rc.5) rejects legacy Pages directory uploads and
directs operators to `wrangler pages deploy`.

**Deploy trigger**: Manual Direct Upload after merging `site/` or CLI help
snapshot (`crates/daemon/tests/integration/snapshots`) changes to `main`. Verify
changed pages, raw HTML, response headers, and download links live on `https://mxr.sh` after each deploy.

**Cloudflare edge headers and HTML directives**:

- `site/public/_headers` sets `Cache-Control: public, max-age=31536000, immutable` on `/_astro/*`, explicit non-overlapping rules on root media and scripts (avoiding `/*.js` wildcards that overlap `/_astro/*`), and `X-Content-Type-Options: nosniff` plus `Referrer-Policy: strict-origin-when-cross-origin` on `/*`. `wrangler pages deploy` uploads `_headers` automatically.
- `site/src/components/Header.astro`, `site/src/components/Footer.astro`, and `site/src/layouts/legal.astro` emit Cloudflare `<!--email_off-->` and `<!--/email_off-->` directives so Cloudflare Email Address Obfuscation does not rewrite example email addresses inside CLI commands or inject `email-decode.min.js`.
- `site/src/components/Head.astro` and `site/src/layouts/legal.astro` preload `recursive-latin-full-normal.woff2`, paired with the metric-matched `Recursive Fallback` `@font-face` in `site/src/styles/custom.css` to keep mobile CLS at zero.

**Public URL**: `https://mxr.sh` (configured in `site/astro.config.mjs`), also
serving `https://www.mxr.sh` and `https://mxr-mail.pages.dev`.

Local checks:

```bash
npm --prefix site run generate
npm --prefix site run validate
npm --prefix site run build
```

Post-deploy live checks (expect `0` for the obfuscation count and `HTTP/2 200` with both security headers):

```bash
curl -s https://mxr.sh/ | awk '/email-protection/{c++} END{print c+0}'
curl -sI https://mxr.sh/ | grep -iE '^(http/|x-content-type-options|referrer-policy)'
```

---

## Privacy & Terms pages

The `site/src/pages/privacy.md` and `site/src/pages/terms.md` pages are the public legal pages for Google OAuth verification and users evaluating mxr.

The root `PRIVACY.md` and `TERMS.md` files remain the repository-facing copies.
The site pages carry Astro frontmatter and use `site/src/layouts/legal.astro`, so
they are maintained as parallel Markdown pages rather than copied by a build
script. When policy text changes, update both the root file and the matching
site page in the same PR.

Local check:

```bash
cd site
npm run build
```

---

## Content Strategy

### Docs alongside implementation

Documentation is written as features are implemented, not after. Each implementation PR that adds user-facing functionality should include corresponding doc updates.

### Generated references

The CLI reference is generated from clap help output. The API reference
is generated from the bridge OpenAPI example. The docs build runs both
before validation.

```bash
npm --prefix site run generate
```

`generate-cli-reference.mjs` owns the human examples added to generated
CLI pages. Do not hand-edit generated command pages for wording drift;
change the generator input instead.

Regenerate the tracked API document after changing its Rust source, then check
it without rewriting the input:

```bash
bash site/scripts/dump-openapi-spec.sh
bash site/scripts/dump-openapi-spec.sh --check
```

The API explorer reads `site/public/openapi.json`, published at `/openapi.json`.
Update mode keeps that committed file when Cargo is unavailable, so npm-only
hosting can still build the site. Rust-equipped OpenAPI CI runs `--check` before
any step can refresh its committed input; check mode requires Cargo and rejects
missing or stale artifacts.
It compares every JSON value, including `info.version`; whitespace and object-key
order are ignored. Updates validate a complete export before atomically replacing
the file. A check fails if its input changes during export; retry on a stable checkout.

Release-please updates `info.version` alongside the Cargo versions through its
JSON extra-file updater. The offline version-only release fixture exercises the
real updater and recompiles the exporter before checking freshness. See
[release versioning](17-release-pipeline.md#versioning).

Freshness proves agreement with the declared Rust route inventory, not complete
route or request/response-schema coverage. Some operations still carry metadata
only; keep that limitation visible in the API explorer.

### Writing guidelines

The full writing principles — voice, page shape, recipe pattern, anti-
patterns, reviewer checklist — live in [`docs/guides/writing-docs.md`](../guides/writing-docs.md).
The headline rules are:

- Use second person ("you") not third person ("the user").
- Show the command first, explain after. Terminal users want to copy-paste.
- Every section ends with at least one runnable `mxr` invocation.
- Every CLI command, every flag, every config key gets a page.
- Recipes are mandatory where composition is possible.
- One Diátaxis quadrant per page (tutorial / how-to / reference / explanation).
