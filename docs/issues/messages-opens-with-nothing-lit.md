# Messages opens with no row lit

**Status:** open · **Found:** 2026-12-01, [interface craft audit](../research/interface-craft-2026-12-01.md), at `c2240b0a1`

Every other mode lights its first row when it opens. Messages lights none until the first `j`, so `Enter` and `e` do nothing while the status strip says "Enter open". D124 (W2 amendment) says the first row of a list is lit when the page opens.

## Smallest fix

Light the first row without opening it. Opening a person is what puts `?person=` in the URL today, so the lit row and the open person need to be two values. Check BK's "no message opens by itself" (2026-10-09).
