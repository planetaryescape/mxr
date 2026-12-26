# `from:` and `to:` find a whole address only

**Status:** open · **Severity:** medium · **Found:** 2026-12-26 (web design review, round 8)

`from:samir` finds nothing, although the mailbox has mail from Samir Patel.
`from:launchpad.example` and `from:"Sam Okafor"` find nothing too. Only a whole
address matches: `from:samir@launchpad.example`.

The engine does this by design, but people expect a name to match, as in other
mail apps. The web app now says that a whole address is needed and offers
"Search for samir".

A fix changes the search engine: `from:` and `to:` must also match a word of
the name, and a domain. Saved searches and rules use the same words, so check
what an existing `from:` rule would match after the change.
