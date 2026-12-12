# PRODUCT.md

Strategic context for design work. Answers who, what, why.

## Register

**brand** — the landing page, marketing site, splash content, GitHub
README, install pages. Design IS the product here; the site has to
do positioning work, not serve a logged-in workflow. The human clients themselves
use a separate **product** register, but it's not the focus of design
work right now.

## Developers want to use their existing mail in their own tools

mxr is a local email runtime. The provider still receives mail. One daemon
syncs each account into a local mailbox and indexes it for offline search.
The CLI, agents and custom clients share that mailbox. The daemon sends
changes back to the provider.

Show developers how to use one message from the shell, an agent they
already use and a client they can build. Let them try the example on
sample mail before connecting a personal account.

## Check the first visit

1. Can a reader tell who receives mail and where the local copy lives?
2. Can they find an install command?
3. Can they try a search without an account and leave the demo?
4. Can they see the same email in more than one tool?
5. Can they follow the example into real client code?

Make sync limits and per-client permissions clear when they affect the task.

## Brand personality

- **Editorial, with technical detail in its place.** The website
  presents the runtime in plain language, then uses command examples
  and references where readers need them. Readers can choose a client.
- **Restrained, then sharply punctuated.** Deep blue and pale blue
  surfaces with cyan and small yellow accents. Color earns its place.
- **Honest, not performative.** "Show, don't compare." Concrete
  scenarios over adjective lists. No "blazing fast." Cite numbers
  or stay quiet.
- **Gracious about prior art.** mutt, neomutt, aerc, himalaya,
  notmuch are named, credited, and given specific attribution for
  what mxr inherits. Not adversarial.

## Anti-references

Strict avoidance list. If the design starts to look like any of
these, restart that section.

- **SaaS-cream landing pages.** White / off-white background,
  Inter / Roboto / system-ui body, purple-to-pink gradient hero,
  centered headline + two CTAs, identical feature card grid, three
  testimonial quotes in cards, small footer with company columns.
- **Agent-tool sludge.** "AI-native" / "agent-first" as a tagline.
  Robot icons. Chat-bubble illustrations. Hot pink + black + space
  imagery.
- **Hero-metric template.** Big number, small caption, three
  supporting stats below, gradient accent. The SaaS cliché.
- **Generic developer-tool fonts.** The site uses its self-hosted
  Recursive variable font across display, body and code roles.
- **Comparison matrices that pit mxr against named competitors.**
  Adversarial framing tests as bad positioning. Lineage section
  replaces this.
- **"All-in-one"** as a claim. Table stakes for any MUA, fails the
  trade-off test.
- **Em dashes** in copy. The user reviews for these.

## Strategic principles

1. **Lead with the runtime's user value.** Explain local ownership,
   synced history, common mail operations and human review. The daemon,
   search index and protocol are the mechanism; introduce them after
   the visitor understands the task.
2. **Trade-off test on every claim.** Could a credible competitor
   claim the opposite? "Local-first" passes (cloud-first is a
   real choice). "Fast" fails (no one says "we're slow"). Fail
   the test → rewrite.
3. **Lineage is a real section, not a footnote.** Each predecessor
   gets specific attribution for what mxr inherits. mxr's own
   contributions render as a different visual class so they're
   clearly the new thing, not a re-pitch.
4. **Install lives near the top.** A reader who already trusts
   the project should be able to install in two scrolls.
5. **No lock-in framing in both directions.** "Gmail can die
   without you" + "you can keep using Gmail" form a pair. Both
   are about user control of their data.
6. **Local ownership and agent access lead together.** A synced local
   mailbox gives people, scripts and agents shared mail state. State
   these benefits without measured speed or development-cost promises.

## Accessibility & inclusivity needs

- **Keyboard access.** Keep the website usable from the keyboard, and
  present the TUI alongside other product surfaces.
- **prefers-reduced-motion respected.** The lineage section's
  staggered reveal already honors it; any new motion must too.
- **Light + dark themes.** The site already supports both via
  `:root[data-theme='light']` overrides. New design must work in
  both.
- **WCAG AA contrast minimum** for all body text against any
  surface (light or dark theme).
- **Mobile readable.** The landing page should work on a phone
  even though the product itself runs on a laptop. Mobile users
  read the marketing site too.
