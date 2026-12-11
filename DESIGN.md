# DESIGN.md

Visual system documentation, derived from `site/src/styles/custom.css`
for consistent visual output. Format follows the
[Google Stitch DESIGN.md schema](https://stitch.withgoogle.com/docs/design-md/format/).

## Theme

**Deep-ocean, editorial.** Dark-default with a navy ink surface
(`#071522`, never `#000`), bright cyan signal (`#57d5ff`), and a
small yellow cue (`#ffd166`). Light theme becomes pale blue paper
with deep navy text and a darker cyan accent. The vocabulary is
publishing-meets-shell: column rules, section folios (`§ 01`),
shell prompts, monospace as texture, no cards, no grain, no
gradients.

The scene sentence: *someone whose agent already handles coding opens
mxr's site to see whether that agent can work with a mailbox they own.
They should understand the local runtime, then see where the human
client and client-specific permissions fit.* The site explains the
runtime; it does not prescribe a redesign of the application.

## Color

OKLCH-style relationships, expressed as hex tokens in CSS. Never
use `#000` or `#fff`; the surface always carries a little blue.

### Tokens (dark theme, default)

| Role | Token | Value | Notes |
|---|---|---|---|
| Surface | `--ink` | `#071522` | Page background, deep navy |
| Surface elevated | `--ink-elev` | `#0a1b2b` | Workbench stage, code headers, mobile menu panel |
| Surface raised | `--ink-soft` | `#0d2234` | Code blocks, install command background |
| Surface fold | `--ink-fold` | `#132c42` | Inline code, kbd elements |
| Text 1 | `--paper` | `#f4f9fc` | Body, headings, primary text |
| Text 2 | `--paper-soft` | `#c7d8e5` | Tagline, prose |
| Text 3 | `--paper-mute` | `#8fa8bc` | Captions, masthead, muted labels |
| Text 4 | `--paper-faint` | `#587088` | Decoration and tertiary rules only |
| Rule | `--rule` | `#294963` | Section dividers, panel borders |
| Rule soft | `--rule-soft` | `#18354d` | Inner row dividers |
| Brand accent | `--signal` | `#57d5ff` | Cyan; primary CTA, prompts, hover |
| Brand soft | `--signal-soft` | `#0b3a4b` | Selection background, copy-success state |
| Brand deep | `--signal-deep` | `#bfefff` | Inline code color, accent-high |
| Quiet | `--quiet` | `#ffd166` | Yellow; small status and window cues |

### Tokens (light theme)

| Token | Value | Notes |
|---|---|---|
| `--ink` | `#f4f9fc` | Pale blue paper surface |
| `--ink-elev` | `#ffffff` | Workbench stage, buttons, mobile menu panel |
| `--ink-soft` | `#e7f1f7` | Raised surface, code blocks |
| `--ink-fold` | `#d7e7f0` | Inline code, kbd elements |
| `--paper` | `#10263b` | Primary text |
| `--paper-soft` | `#2f4a62` | Body |
| `--paper-mute` | `#506b82` | Captions |
| `--paper-faint` | `#8aa0b2` | Decoration only |
| `--rule` | `#b9cedc` | Dividers |
| `--rule-soft` | `#d5e4ee` | Inner rows |
| `--signal` | `#006f93` | Cyan on pale paper |
| `--signal-soft` | `#d5eff7` | Active selection surface |
| `--signal-deep` | `#004f6a` | Inline code color, accent-high |
| `--quiet` | `#7a5400` | Amber status cue |

### Color strategy

**Restrained.** Navy and pale blue carry most of the surface. Cyan
`--signal` appears on shell prompts, primary CTA, hover states,
the hero accent, and selected controls. Yellow `--quiet` is a
small status cue, under 3% of any one screen.

This is a deliberate departure from the GitHub-green +
saturated-everything template common to dev tools. mxr's surface
is calm; the accents earn their place.

## Typography

**One typeface.** [Recursive](https://www.recursive.design/) variable
font, self-hosted through Fontsource. Variation axes (`wght`, `CASL`,
`MONO`, `slnt`) generate every voice the page needs without
loading a second family.

### Stack

```css
--font-display:  'Recursive Variable', 'Recursive Fallback', ui-sans-serif, system-ui, sans-serif;
--font-body:     'Recursive Variable', 'Recursive Fallback', ui-sans-serif, system-ui, sans-serif;
--font-mono:     'Recursive Variable', ui-monospace, monospace;
```

`Recursive Fallback` uses `size-adjust: 111%`, `ascent-override: 95%`, `descent-override: 25%`, and `line-gap-override: 0%` over local sans-serif fallbacks to minimize layout shift during webfont swap (measured at `0` mobile CLS on `https://mxr.sh` in Chrome Lighthouse). `site/src/components/Head.astro` and `site/src/layouts/legal.astro` preload `recursive-latin-full-normal.woff2`.

### Variation axis presets

| Preset | Variation | Use |
|---|---|---|
| `--rec-display` | `wght 800, CASL 0, MONO 0, slnt 0` | Hero h1, section h2 |
| `--rec-display-italic` | `wght 800, CASL 0, MONO 0, slnt -10` | Hero accent span, section em |
| `--rec-headline` | `wght 650, CASL 0, MONO 0, slnt 0` | h3, setup and install headings |
| `--rec-body` | `wght 400, CASL 0.55, MONO 0, slnt 0` | Prose body |
| `--rec-body-em` | `wght 600, CASL 0.55, MONO 0, slnt 0` | strong, emphasis |
| `--rec-body-italic` | `wght 400, CASL 0.55, MONO 0, slnt -10` | Italic prose |
| `--rec-meta` | `wght 500, CASL 0, MONO 1, slnt 0` | Mastheads, folios, labels (all-mono) |
| `--rec-mono` | `wght 400, CASL 0, MONO 1, slnt 0` | Code, CLI examples |
| `--rec-mono-em` | `wght 600, CASL 0, MONO 1, slnt 0` | Bold mono accents |

### Roles

| Role | Variation | Notes |
|---|---|---|
| Hero headline | `--rec-display` | `clamp(2.35rem, 4.6vw, 4.1rem)` (`clamp(2.4rem, 3.3vw, 3.35rem)` at `>= 1080px`); line-height 1.02; letter-spacing -0.035em |
| Section header | `--rec-display` | `clamp(1.55rem, 2.7vw, 2.2rem)`; ruled top border in `--paper` |
| Body | `--rec-body` | line-height 1.62; section prose caps at `58ch` (`.section-lead` at `62ch`) |
| Mono / code | `--rec-mono` | `font-feature-settings 'ss01', 'ss02', 'ss03'` globally |
| Tabular numbers | `--rec-mono` + `font-variant-numeric: tabular-nums` | Search dates, sidebar counts |

### Anti-rules

- **No Inter, Roboto, Space Grotesk, IBM Plex, system-ui** as
  primary display. Recursive is the chosen distinctive voice; one
  variable font covers display, body, and mono.
- **Hierarchy through scale + weight + variation axes.** No
  `background-clip: text` gradients. No three-color gradient text.
- **Em dashes are banned** in copy. Use commas, colons, periods,
  parentheses. Also not `--`.

## Spacing & rhythm

8px base, with rhythm driven by section scale rather than a flat grid. Section padding uses `clamp(2.4rem, 4.8vw, 3.8rem)` block; inner spacing ranges from `0.4rem` to `1.5rem`.

Sections sit at `max-width: 86rem` (`90rem` for the desktop hero grid at `>= 1080px`) with `padding-inline: clamp(1.25rem, 4vw, 3.5rem)`. Section prose caps at `58ch` (`62ch` for `.section-lead`). Hero `h1` caps at `17ch` (`15ch` at `>= 1080px`).

## Components & motifs

### Section folios

Every `.landing-section[data-folio]` gets a `§ 01`-style folio
number rendered via `::before` with the `data-folio` attribute,
in mono-meta variation, lowercase, 0.72rem. This is the editorial
taxonomy move (Linear-inspired).

### Section headers

Each `<h2>` in `.landing-section` has a 1px top border in
`--paper` and 0.75rem padding-top. Display variation, weight 800,
italics get the cyan accent and `slnt -10`. No shell-prompt
prefix on h2 (folios cover that role).

### Hero & interactive workbench

On desktop (`>= 1080px`), the hero is a two-column composition (`minmax(25rem, 0.96fr) minmax(32rem, 1.04fr)`). The left column holds the mono category rule, display headline (`--rec-display` + `--signal` italic accent), tagline, single-row Apple silicon, Intel Mac, and docs actions, single-line trust metadata, provider list, and collapsible developer CLI disclosure (`brew install planetaryescape/mxr/mxr`). The right column holds the interactive workbench switching between the Mac app (interactive Now, Messages, To do, Archive, and Assistant proof views) and real recorded TUI, CLI, and agent demos. Inside the Mac preview, `e done`, `Copy ref`, `Apply (y)`, `Send back (n)`, and `Exact call (x)` (showing the `--all --dry-run` and `--all --preview-token TOKEN` workflow) respond to both clicks and scoped keyboard shortcuts (`e`, `y`, `n`, `x`). On narrow screens the columns stack and the workbench sidebar becomes a wrap-friendly tab bar.

### Five modes (§01)

Asymmetric two-column band: a ruled six-row ledger (Now, Messages, To do, Updates, Reading, Archive) on the left beside inspectable CLI rules (`mxr now`, `mxr modes why`, `mxr reclassify --dry-run`) and an illustrative offline session log on the right.

### Search section (§02)

Interactive preset buttons (`supplier contracts`, `replies you owe`, `invoices & receipts`) switch the `$` query line and the ruled result rows directly below it. Date in `--quiet` tabular-nums, sender in `--paper` mono-em, subject in `--paper-soft` body, attachment type in `--paper-mute`. Below the results sit a two-column prose and analytics command coda.

### Agent transcripts & safety boundaries (§03)

Two-column spread pairing italic `--rec-body-italic` prompts (with 2px `--paper` quote border) and mono command runs on the left with the daemon safety contract panel (MCP profile gates, `--dry-run`, origin rules, data boundary) and real `mxr search --format json` schema peek on the right.

### Two-way sync & surfaces (§04)

Three-column comparison (other client, Gmail History API / Outlook OAuth2 / IMAP CONDSTORE+IDLE, mxr after sync) above a 2x2 ruled grid for the four surfaces (Mac app with a bottom `.surface-meta-bar`, TUI, CLI, MCP & Agent) and a compact three-column hairline strip for daily mail tools.

### Install & documentation (§05)

Three inline install methods (Mac app `.dmg` buttons, a compact copyable `.install-cmd-box` for `brew install --cask planetaryescape/mxr/mxr-desktop`, and Linux / Cargo / binaries) above a boxed three-step runline (`mxr demo` with copy button, `mxr accounts add gmail`, `mxr`) and a two-column documentation route index, closing on the open-source endplate.

### Docs, API explorer & legal pages

Starlight chrome (header search, theme selector, sidebar active state, inline code, Expressive Code frames, tables, asides, pagination) and the Scalar API route inventory (synced to `<html data-theme>` with `hideDarkModeToggle: true`) inherit the deep-ocean dark and pale-blue light token sets from `custom.css`. The standalone legal layout (`site/src/layouts/legal.astro`) mirrors the same dark and light palette inline via `prefers-color-scheme` (with slightly softer light-mode steps `--ink-soft: #e5f0f6`, `--paper-soft: #344f66`, and `--paper-mute: #536e84`). Overflowing docs and legal tables scroll horizontally and receive `tabindex="0"` and an accessible label after `DOMContentLoaded`, `document.fonts.ready`, and `resize`. On mobile splash pages, the header provides a theme toggle synced with `StarlightThemeProvider.updatePickers` and a disclosure navigation menu.

## Motion

Ease-out curves, never bounce or elastic. Video tabs pause when hidden, show an explicit pause/play control, and default to paused under `prefers-reduced-motion`. Subtle hover transitions remain on links, action buttons, and copy controls.

Forbidden: layout-animating properties, parallax scrolling,
scroll-jacked transitions, marquee text, animated background
shaders.

## Backgrounds

Flat navy ink, no gradient overlays, no noise, no scanlines, no
glassmorphism. The page is a publication on deep blue paper. Texture
comes from typography, ruled lines, and column rhythm.

## Forbidden defaults (the AI-slop guardrails)

- Side-stripe `border-left` greater than 1px on cards as a
  decorative accent. The 2px border on `.agent-prompt` is a
  blockquote convention in `--paper` body color, not an accent
  stripe.
- `background-clip: text` gradient text.
- Glassmorphism / `backdrop-filter: blur(...)` as default.
- Hero metric template (big number + small caption + three stats).
- Identical card grids stamped out for "features."
- Modals where progressive disclosure would do.
- Marquees / scrolling text strips that act as logo walls in
  disguise.
- Em dashes in copy.
