# The weights that find a code

Retraining needs stable Rust, Cargo and `uv` for Python, NumPy and SciPy. Run the commands from the repository root.

`mail-codes` first lists every value in an email that could be a code. Then it
looks for signs around each one: its shape, its place on the page, the words
before and after it, and phrases such as "sign in" or "order number" in about
30 languages. Each sign has a weight. The value with the highest total is the
code, if the total is high enough.

`fit.py` finds the weights and writes `src/signs.bin` and `src/weights.rs`. Do
not change them by hand.

## Change the finder

Run the commands from the repository root.

1. Change `src/candidates.rs` or `src/signs.rs`, or a phrase in `src/cues.rs`.
2. Measure the change on emails that the fit did not see:

   ```bash
   uv run --with numpy --with scipy python training/fit.py cross-validate
   ```

3. Write the new weights and run the tests:

   ```bash
   uv run --with numpy --with scipy python training/fit.py write
   cargo test -p mail-codes
   ```

`SHOW` is the total that a value needs. It is in `src/lib.rs` and in `fit.py`.
Change both. A higher number shows fewer wrong codes and misses more real ones.

## The emails

Every email in this folder is invented. No real mail is here, and none may be
added. A model wrote them from short orders, such as "bank, Polish, 6 digits,
the code is in the subject only".

| File | Holds |
|---|---|
| `emails/mixed.jsonl` | All kinds of sign-in and other mail |
| `emails/hard.jsonl` | Mail with values that look like codes: vouchers, references, account numbers |
| `emails/fields.jsonl` | Codes with other numbers close to them, long and rare shapes, and single sentences |
| `../tests/held-out.jsonl` | Emails that the fit never reads. `tests/held_out.rs` holds the lowest score that may ship. |

`{{CODE}}` marks the place of the code. `fit.py` puts a new value there, in
three shapes for each email, so the fit learns the place and not the value.

The field `kind` is the right answer:

| Kind | The email gives |
|---|---|
| `s` | a code to type now: to sign in, to verify, or to approve something |
| `a` | a value for later: a meeting passcode, a door code, a first password |
| `n` | no code |

The fit leaves the values of kind `a` out, because people disagree about them.
The finder shows some of them.
