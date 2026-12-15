# mail-judge

Sorts an email into the piles it belongs to, and says why. One email can belong
to more than one pile.

| Pile | Holds | Example |
|---|---|---|
| `Messages` | A person wrote it, to you or to a small group | a letter, a reply, a question from a colleague |
| `Notices` | A system sent it because of something you did or have | a receipt, a code, a booking, an alert |
| `Newsletters` | It went to many people | a newsletter, an offer, an announcement |
| `Todos` | It leaves you with something to do | a bill to pay, a form to sign, a question that somebody waits on |
| `Records` | It holds something to find again in a year | a receipt, a contract, a certificate |

Every email has one main pile: Messages, Notices or Newsletters. Todos and
Records come on top, so a bill can be in Notices, Todos and Records.

It runs on the device. It calls no service, reads no clock and keeps no state,
so the same email always gets the same answer. It needs no setup and no
download. You can use it without mxr.

## Use it

Add this line under `[dependencies]` in your Rust project's `Cargo.toml`.

```toml
mail-judge = "0.1"
```

```rust
use mail_judge::{judge, Email, Headers, Pile, Relationship, Text};

let headers = Headers::parse("Auto-Submitted: auto-generated\r\n");
let text = Text::plain("Invoice 5521. Amount due: £84.00. Please pay by 30 June.");

let verdict = judge(
    &Email {
        from_name: "Northside Gas",
        from_address: "billing@northside.example",
        subject: "Your gas bill is ready",
        headers: &headers,
        text: &text,
        files: &["invoice-5521.pdf"],
        ..Email::default()
    },
    &Relationship::default(),
);

assert_eq!(verdict.main.pile, Pile::Notices);
assert!(verdict.holds(Pile::Todos));
assert!(verdict.holds(Pile::Records));
for placed in verdict.piles() {
    let reason = placed.reason.map_or("its wording", |reason| reason.text());
    println!("{:?}: {reason}", placed.pile);
}
```

To try the example in a local checkout, pass the paths to your own `.eml` files.

```bash
cargo run --example judge -- examples/receipt.eml
```

## Read the verdict

| Field | Use |
|---|---|
| `main` | Messages, Notices or Newsletters: the one that costs least if it is wrong. It is worse to hide a person's email than to show a newsletter. |
| `others` | The other piles that the email belongs to. Show the email in each one, or ignore this. |
| `odds` | The odds of each pile, in the order of `Pile::ALL`. The first three add up to 1. Todos and Records each stand alone. |

`verdict.piles()` gives them all, the main one first, and `verdict.holds(pile)`
checks one. Each pile comes with:

- `sure`: `false` when the evidence is thin. Treat the pile as a guess.
- `reason`: the sign that counted most. `text()` gives a short English phrase.

## Give what you have

Every field of `Email` and `Relationship` has a default.

- **Headers help most.** Pass the raw header block to `Headers::parse`, or
  split headers to `Headers::read`.
- **`Text::plain` leaves out quoted replies.** If your parser already knows
  which part the sender wrote, use `Text::read`. `Text::html` reads a page and
  leaves out text that a reader cannot see.
- **`files` takes the names of the attached files.** They help to find Records.
- **`Relationship` holds what the email does not say**: whether you wrote to
  the sender before, and whether the conversation has an email from you.
- **`judge_with_corrections`** applies prior user [`Correction`]s stored from
  [`profile`] to comparable future mail from the same sender or mailing list,
  while leaving unlike mail from that sender unchanged.
- **Keep `Headers` and `Text`** if you judge an email again. To build them
  costs more than to judge.

## How well it works

The figures come from one person's real mail: senders and layouts that the fit
did not see, graded once. Each layout counts once, so a shop that sends 300
copies of one receipt does not decide the score. The second column is the list
of hand-written rules that this crate replaced in mxr.

| Question | This crate | Hand-written rules |
|---|---|---|
| Is the main pile right? | 92.6% | 79.2% |
| Is it in a pile where it belongs? | 97.0% | not measured |
| Is a person's email in Messages? | 84.7% | 73.9% |
| Is an automatic email wrongly in Messages? | 2.4% | 9.7% |
| Records (F1) | 81 | - |
| Todos (F1) | 60 | - |

Todos is the weak one. It is right for about 6 in 10 real emails, so use it to
suggest, not to decide. Your mail is different, so measure it on your own.

## What it does not do

- It does not find spam or fraud. Judge an email only after your spam filter.
- It knows phrases in 11 languages, and English best.
- A new version can judge the same email differently. Judge stored email
  again after an upgrade.

## Change the weights

[Train the weights](https://github.com/planetaryescape/mxr/blob/main/packages/mail-judge/training/README.md) with the invented emails in this repository.

## Check a fresh checkout

Install Git and stable Rust with Cargo. Use `--all-features` to run the accuracy test on emails excluded from training.
Cargo fetches [mail-signs](https://github.com/planetaryescape/mxr/tree/main/packages/mail-signs) from crates.io.

```sh
git clone https://github.com/planetaryescape/mxr.git
cd mxr/packages/mail-judge
cargo test --locked --all-features
```

## Licence

MIT or Apache-2.0, at your choice.
