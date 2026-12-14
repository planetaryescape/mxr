# An order sent in two parcels shows as one delivery

**Status:** open · **Severity:** medium · **Found:** 2026-12-14 (first scan of a real mailbox with the parcel finder, D202)

A shop can send one order in two parcels. When its emails give an order number
but no tracking number, mxr finds the delivery by the order number. The two
parcels then become one delivery:

1. The shop sends "Dispatched" for parcel A and "Dispatched" for parcel B.
2. The shop sends "Delivered" for parcel B.
3. The delivery becomes "Delivered", with the items of parcel A. Parcel A is
   still on its way, and it is no longer on the active list.

Amazon does this often. Its emails give no tracking number, but the items in
each email tell the two parcels apart.

A correction needs a second key for a parcel without a tracking number, such as
the items or the shop's own shipment id in the link. Start in `find` in
`crates/deliveries/src/lifecycle.rs`.
