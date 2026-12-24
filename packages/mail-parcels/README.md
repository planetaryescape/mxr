# mail-parcels

Finds the parcel in an email: where it is now, its tracking number, its order
number, its courier, and when it arrives.

An advert, a digital purchase, a hot meal, groceries, goods that you send back
and goods that you send to somebody else are not parcels on their way to you,
and give nothing.

It runs on the device. It calls no service, reads no clock and keeps no state.
It needs no setup and no download, and it uses no part of mxr.

## Use it

Add this line under `[dependencies]` in your Rust project's `Cargo.toml`.

```toml
mail-parcels = "0.1.5"
```

```rust
use mail_parcels::{find_parcel, Email, Stage};

let parcel = find_parcel(&Email {
    sender: "Northside Lamps northside.example",
    subject: "Your order is on its way",
    texts: &["Good news, we posted your lamp today.\n\
        It should arrive on Thursday 12 May between 10:30 and 14:30.\n\
        Order number: 48210\n\
        Royal Mail tracking number: AB 1234 5678 9GB"],
})
.unwrap();

assert_eq!(parcel.stage, Stage::Moving);
assert_eq!(parcel.order.as_deref(), Some("48210"));
assert_eq!(parcel.tracking.as_deref(), Some("AB123456789GB"));
assert_eq!(parcel.courier, Some("Royal Mail"));
assert_eq!(parcel.arrival.unwrap().day, "Thursday 12 May");
```

Give `texts` each text that the email has, the best one first: the visible text
of its HTML page, then its plain text. Keep the line breaks. Leave `sender`
empty if you do not know it.

It returns `None`, or a `Parcel` with:

| Field | Holds |
|---|---|
| `stage` | What the email says is true now: `Ordered`, `Preparing`, `Moving`, `Today`, `Missed`, `Collect`, `Delivered`, `Problem`, `Back` or `Cancelled`. |
| `tracking` | The tracking number, in capitals and without spaces. |
| `order` | The shop's order number, as the email shows it. |
| `courier` | The company that carries it: the sender if that is a courier, or else the form of the tracking number, or else the name in the text. |
| `arrival` | The words that say the day and the hours, such as "tomorrow" and "10:30am". Read them from the day the email was sent. |
| `odds` | How sure it is that the email is about a parcel, from 0.7 to 1. |

One parcel sends many emails. To follow it, join the emails that share a
tracking number or an order number, and keep the latest stage.

## Read full probabilities and every tracking number

Call `assess_parcel` when your caller needs the full score instead of a single
`Option<Parcel>`. It returns an `Assessment` even when `parcel_odds` stays
below the `0.7` display threshold:

```rust
use mail_parcels::{assess_parcel, Email, Kind};

let assessment = assess_parcel(&Email {
    sender: "Northside Lamps northside.example",
    subject: "Order 48210 dispatched in two boxes",
    texts: &["Your order has left our warehouse.\n\
        Tracking: AB 1234 5678 9GB\n\
        Second box tracking: CD 9876 5432 1GB"],
});

assert_eq!(assessment.kind, Kind::Parcel);
assert!(assessment.parcel_odds >= 0.7);
assert!(assessment.stage_margin >= 0.0);
assert_eq!(assessment.tracking_numbers.len(), 2);
```

| Field | Holds |
|---|---|
| `kind` | Highest-scoring class: `Parcel`, `Meal`, `Return`, `Sent` or `None`. |
| `kind_odds` | Probabilities for `Kind::ALL` in order. |
| `parcel_odds` | Probability that the email is about a parcel for the reader, from 0 to 1. |
| `stage`, `stage_odds`, `stage_margin` | Top stage, its probability, and its gap over the runner-up stage. |
| `tracking`, `tracking_numbers` | Best tracking number and every positive-scoring tracking candidate across all texts. |
| `order`, `courier`, `arrival` | Extracted order number, courier name, and arrival words. |
| `parcel` | `Some(Parcel)` when `parcel_odds` reaches `0.7`, or `None`. |

## How well it works

These figures come from 9,675 different email layouts in one person's mail,
labelled by a language model. Of these, 2,691 are about a parcel for that
person. The finder learned only from invented emails. Its signs were chosen
while looking at this mail, so expect a little less on other mail.

| | Rules it replaces | This crate |
|---|---|---|
| Parcel emails it finds | 23.9% | 91.6% |
| Times it is right when it shows a parcel | 85.9% | 92.7% |
| Right stage | 66.4% | 87.1% |
| Tracking numbers it finds | 39.7% | 94.7% |
| Order numbers it finds | 14.5% | 85.7% |

It finds the arrival day in 89.1% of the emails that give one, and is right
92.0% of the time. Some layouts repeat many times. Counted by email, it finds
85.8% of the parcel emails and is right 92.1% of the time.

On 480 invented emails in about 30 languages that the fit never saw, it finds
91% of the parcels, is right 94% of the time and gives the right stage in 85%.

Most wrong stages are between neighbours, such as `Preparing` and `Moving`.

## What it does not do

- It does not check who sent the email. Fake parcel emails are common, so do
  not follow a link because this crate found a parcel.
- It does not check a tracking number against the courier's rules.
- `find_parcel` returns one parcel per email with the first tracking number.
  Use `assess_parcel` to read every positive-scoring candidate in
  `tracking_numbers`.
- It reads arrival days in English, German, French, Spanish, Dutch, Italian,
  Portuguese, Japanese and numeric formats. It finds parcels in about 30
  languages.
- It scans up to 32,000 raw characters of each text to strip invisible
  preheader characters and excess whitespace, then scores the first 8,000
  visible characters. If the first text stays below `0.7`, it checks later
  texts before giving up.

## Change the weights

[Train the weights](https://github.com/planetaryescape/mxr/blob/main/packages/mail-parcels/training/README.md) with the invented emails in this repository.

## Check a fresh checkout

Install Git and stable Rust with Cargo. The tests use invented tracking numbers. They never contact a courier.
Cargo fetches [mail-signs](https://github.com/planetaryescape/mxr/tree/main/packages/mail-signs) from crates.io.

```sh
git clone https://github.com/planetaryescape/mxr.git
cd mxr/packages/mail-parcels
cargo test --locked --all-features
```

## Licence

MIT or Apache-2.0, at your choice.
