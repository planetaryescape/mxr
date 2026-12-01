# Messages opens with no row lit

**Status:** open · **Found:** 2026-12-01, [interface craft audit](../research/interface-craft-2026-12-01.md)

Every other mode lights its first row when it opens. Messages lights none until the first `j`. `Enter` now lights and opens the first person, so the strip's "Enter open" is true. `e` still does nothing. D124 (W2 amendment) says the first row of a list is lit when the page opens, and BK's "no message opens by itself" (2026-10-09) says no conversation opens.

## Smallest fix

Light the first row without opening it. Opening a person is what puts `?person=` in the URL today, so the lit row and the open person need to be two values. BK decides.
