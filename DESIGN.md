# DESIGN.md

Visual system documentation, derived from `site/src/styles/custom.css`
for consistent visual output. Format follows the
[Google Stitch DESIGN.md schema](https://stitch.withgoogle.com/docs/design-md/format/).

## Theme

**Deep-ocean, editorial.** Dark-default with a navy ink surface
(`#071522`, never `#000`), bright cyan signal (`#57d5ff`), and a
small yellow cue (`#ffd166`). Light theme becomes pale blue paper
with deep navy text and a darker cyan accent. Use thin rules between sections, a shell prompt for commands and the
envelope illustration to connect email with code. Keep backgrounds flat.

A developer wants to put an email into a tool they already use.
Show what their provider does, what mxr keeps locally and how the
same message reaches their tool. Link to a command they can run and
a client they can inspect.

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
| `--rec-display-italic` | `wght 800, CASL 0, MONO 0, slnt -10` | Hero accent |
| `--rec-headline` | `wght 650, CASL 0, MONO 0, slnt 0` | h3, setup and install headings |
| `--rec-body` | `wght 400, CASL 0.55, MONO 0, slnt 0` | Prose body |
| `--rec-body-em` | `wght 600, CASL 0.55, MONO 0, slnt 0` | strong, emphasis |
| `--rec-body-italic` | `wght 400, CASL 0.55, MONO 0, slnt -10` | Italic prose |
| `--rec-meta` | `wght 500, CASL 0, MONO 1, slnt 0` | Mastheads and labels |
| `--rec-mono` | `wght 400, CASL 0, MONO 1, slnt 0` | Code, CLI examples |
| `--rec-mono-em` | `wght 600, CASL 0, MONO 1, slnt 0` | Bold mono accents |

### Roles

| Role | Variation | Notes |
|---|---|---|
| Hero headline | `--rec-display` | Two lines, up to 4.55rem on desktop and 3.75rem on mobile |
| Section header | `--rec-display` | Up to 3.25rem, with the same line height as the headline |
| Landing page prose | `wght 440, CASL 0` | Line height 1.55, up to 44ch per line |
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

## Landing page

Show what a developer can do with mail before they install mxr.
Explain how mxr syncs existing accounts to the computer. Let readers
try sample mail on the page without an account. The terminal inside
the envelope saves a search as JSON and previews the subject field
from each result. The first search needs only mxr. Keep the plain-text
export with `jq` optional. Show the Homebrew command
beside it on wider screens. On phones, put the command in the
walkthrough so the result stays in view.

Keep the page within 84rem. Alternate text and examples on desktop.
Stack the hero at 960px and the other sections at 900px.

Open the sections with the launch film, across the full content width.
Load it only when the reader presses play. Keep captions available but
off by default.

1. Show how working with email resembles working with files.
   Link the timing for the failed-build query to the search guide.
   Plot the recorded samples. Include the workload, number of runs
   and cache state. The timer stops before `jq`. Compare message
   searches and thread searches separately. Report quota errors.
2. Trace one failed build through the shell, Raycast and an agent.
   Show how all three clients use the same local API.
3. Show where that build lands in Notices. Let readers switch
   between the interactive Mac and TUI previews.
4. Let visitors try the selected query on 2,000 sample messages.
   Keep Mac downloads separate from the CLI install. Warn that
   changing the sample size resets the demo. Show `mxr demo stop`
   before account setup.

The [review of 12 CLI sites](docs/research/cli-homepages-2026-12-20.md) explains the first-run and benchmark choices.

The homepage and the daemon integration test share
`site/scripts/demo-search-examples.json`. If the sample provider
changes, run each command against an isolated demo. Compare the
subjects in the JSON and text files with the preview. A new performance
claim needs measurements of the same query and output format.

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
