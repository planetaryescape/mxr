# How to label an email about a parcel

The reader is the person whose mailbox the email is in. Say if the email is about physical goods that travel to the reader, and what stage they are at. The field `kind` holds the letter below.

## Kinds

- `p` parcel: this email reports on one or more physical items that the reader (or their household) bought or is sent: the order is confirmed, packed, posted, moving, late, ready to collect, at the door, delivered, failed or cancelled before delivery. A bank card, passport or letter sent by courier counts.
- `m` meal: food ready to eat, or groceries, that arrive the same day or in a booked slot.
- `r` return: the reader sends goods back, or gets a return label, or the shop received the return.
- `s` sent: the reader is the seller or the sender, and someone else receives the goods.
- `n` none of these. Examples: adverts and offers, "free delivery", a basket the reader left, a request for a review, a digital purchase, a ticket, a subscription, a service, a ride, a bank statement, a delivery failure of an email, software shipping a feature, general news from a shop or courier, account mail from a courier.

An order confirmation is `p` only when the goods are physical and will be sent or collected. When the email does not say and the shop sells physical goods, choose `p`. A receipt for goods bought and taken away in the shop is `n`. A fake parcel message (phishing) is `n`.

## Stage (kinds p, m, r, s)

What this email says is true now:

- `ordered` the order or payment is confirmed; nothing is packed yet
- `preparing` being packed, label made, or the courier expects it
- `moving` posted, dispatched, shipped, in transit, at a depot, in customs
- `today` with the driver, or arrives today
- `missed` the courier tried and failed, or left a card
- `collect` ready or waiting to be collected
- `delivered` delivered, left somewhere safe, or collected
- `problem` late, lost, damaged, held, address or customs payment needed, out of stock
- `back` going back or gone back to the sender
- `cancelled` the order or delivery is cancelled
