# Arrivals can wait several seconds during a large first sync

Status: open
Found: 25 December 2026

`get_arrivals` places all pending arrivals before it answers (`core/daemon/src/handler/arrivals.rs`, `place_pending`). During the first sync of a 10,000-message mailbox on a busy Mac, one read took 17.5 s. The other reads took 1 to 8 s. After the sync, reads take less than 0.5 s.

Now and the sidebar had the same problem. They now wait half a second at most (D231). The same limit does not work here: `place_pending` tells the other views about a change only when it finishes, so stopping it early would lose those notices.

A fix must send the notices for the mail that is already placed, then let the background pass do the rest.
