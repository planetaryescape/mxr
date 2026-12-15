# The weights that find a parcel

Retraining needs stable Rust, Cargo and `uv` for Python, NumPy and SciPy. Run the commands from the repository root.

`mail-parcels` reads signs in an email and adds up a weight for each sign. It
does this four times:

1. **What the email is about**: a parcel for the reader, a meal, goods that go
   back, goods that the reader sends, or none of these.
2. **The stage** of the parcel.
3. **Which number** is the tracking number, and which is the order number.
4. **Which day and hours** are the arrival.

The signs are words, pairs of words and phrases such as "out for delivery", and
whether they are in the subject, at the top or lower down. For a number or a
day they are the words around it and its form. `src/cues.rs` and
`src/arrival.rs` hold the phrases.

`fit.py` finds the weights and writes `src/*.bin` and `src/weights.rs`. Do not
change them by hand.

## Change the finder

Run the commands from the repository root.

1. Change a sign in `src/email.rs` or `src/signs.rs`, or a phrase in
   `src/cues.rs`.
2. Measure the change on emails that the fit did not see:

   ```bash
   uv run --with numpy --with scipy python training/fit.py cross-validate
   ```

3. Write the new weights and run the tests:

   ```bash
   uv run --with numpy --with scipy python training/fit.py write
   cargo test -p mail-parcels
   ```

The crate `mail-signs` gives the signs around a number. When you change it, fit
`mail-codes` again too.

## The emails

Every email in this folder is invented. No real mail is here, and none may be
added. A model wrote them from short orders, such as "courier, Polish, missed
the reader, 14-digit tracking number".

| File | Holds |
|---|---|
| `emails/mixed.jsonl` | All kinds of parcel mail and other mail |
| `emails/hard.jsonl` | Mail that looks like parcel mail and is not, and parcel mail in unusual words |
| `emails/shops.jsonl` | Layouts of marketplaces, couriers, food apps and front desks |
| `emails/other.jsonl` | Ordinary mail of every kind |
| `../tests/held-out.jsonl` | Emails that the fit never reads. `tests/held_out.rs` holds the lowest score that may ship. |

`{{TRACKING}}` and `{{ORDER}}` mark the places of the numbers. `fit.py` puts new
values there, in three forms for each email, so the fit learns the place and not
the value.

[label-policy.md](label-policy.md) says what each kind and stage means.
