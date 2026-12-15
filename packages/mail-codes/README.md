# mail-codes

Finds the code in an email that asks you to sign in or to confirm something.

The code can be digits, letters, both, or words with hyphens. The email does
not have to call it a code. An order number, a booking reference, a voucher or
a meeting passcode is not a code, and gives nothing.

It runs on the device. It calls no service, reads no clock and keeps no state.
It needs no setup and no download, and it uses no part of mxr.

## Use it

Add this line under `[dependencies]` in your Rust project's `Cargo.toml`.

```toml
mail-codes = "0.1"
```

```rust
use mail_codes::find_code;

let found = find_code(
    "Sign in to Northside",
    &["Enter this to finish signing in:\n\n157 392\n\nIt stops working in 10 minutes."],
);

assert_eq!(found.unwrap().code, "157392");
```

Give `find_code` the subject and each text that the email has: its plain text,
and the visible text of its HTML page (`mail_codes::page_text` reads it). Senders often put the code in only one
of them. Keep the line breaks, because a code often stands alone on its line.
When the email also carries raw headers, call `find_code_in_headers` so an
`OTP-Token` header can supply the code as well.

It returns `None`, or a `Found` with:

| Field | Holds |
|---|---|
| `code` | The code to copy. The spaces that only group the characters are gone, and the hyphens stay. |
| `odds` | How sure it is, from 0.90 to 1. |
| `text` | Which of your texts holds it, from 0. It is empty when only the subject or a header gives the code. |

## How well it works

These figures come from 18,128 real emails of one person, labelled by a
language model. Of these, 606 hold a sign-in code. The
finder learned only from invented emails. Its signs were chosen while looking
at this mail, so expect a little less on other mail.

| | Rules it replaces | This crate |
|---|---|---|
| Codes it finds | 78.5% | 94.2% |
| Times it is right when it shows a code | 75.9% | 97.8% |

It misses most codes that are long strings from a link, and some codes of four
capital letters. On 300 invented emails in about 30 languages that the fit
never saw, it finds 89% and is right 99% of the time.

## What it does not do

- It does not check who sent the email. A fake email can hold a code too.
- It does not say when the code stops working.
- It reads the first 6,000 characters of each text.

## Change the weights

[Train the weights](https://github.com/planetaryescape/mxr/blob/main/packages/mail-codes/training/README.md) with the invented emails in this repository.

## Check a fresh checkout

Install Git and stable Rust with Cargo. The tests use invented codes. You do not need a mailbox or a sign-in service.
Cargo fetches [mail-signs](https://github.com/planetaryescape/mxr/tree/main/packages/mail-signs) from crates.io.

```sh
git clone https://github.com/planetaryescape/mxr.git
cd mxr/packages/mail-codes
cargo test --locked --all-features
```

## Licence

MIT or Apache-2.0, at your choice.
