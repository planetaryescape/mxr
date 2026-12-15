# The weights that judge mail

Retraining needs stable Rust, Cargo and `uv` for Python, NumPy and SciPy. Run the commands from the repository root.

`mail-judge` sorts an email into Messages, Notices or Newsletters, and says
whether it also belongs in Todos and Records. The files here use older mxr
names: the home `updates` is Notices and `reading` is Newsletters, and the
fields `todo` and `record` hold the other two answers. The crate looks for named signs (a List-Id, a bulk
service, a reply to something you wrote, an order number) and adds up a
weight for each one. A table of word weights adds what the wording says. It
runs on your machine, calls no model and sends nothing anywhere.

Nobody sets those weights by hand. `fit.py` finds them from labelled emails,
and writes `src/weights.rs` and `src/words.bin`. The shipped weights learned
from the invented emails in this folder and from counts of one mxr owner's
labelled mail. [Private mail stays out of the repository](#private-mail-stays-out-of-the-repository)
says what that leaves in the files.

Set `MXR_SOURCE` to the path of a clean [mxr](https://github.com/planetaryescape/mxr)
checkout that uses the published crate. The fitter builds mxr's benchmark
against your local classifier. Cargo can update that checkout's lockfile.
The library and its tests work without mxr.

## Change the judge

1. Change a sign in `src/signs.rs` or a phrase in `src/cues.rs`.
2. Measure the change on mail that the fit did not see:

   ```bash
   uv run --with numpy --with scipy python training/fit.py cross-validate
   ```

   Each line leaves one author's emails out of the fit, then grades them.
3. Write the new weights, and test the classifier:

   ```bash
   uv run --with numpy --with scipy python training/fit.py write
   cargo test --locked --all-features
   ```

`fit.py` builds the daemon's test binary and reads the signs from it, so the
fit and the app see each email the same way. Set `MXR_TEST_BINARY` to use a
binary that you already built.

`write` without a file fits on the invented emails only. That gives a weaker
judge than the shipped one. To keep the gain from real mail, give `write` the
file of counts:

```bash
uv run --with numpy --with scipy python training/fit.py write counted.npz
```

## Private mail stays out of the repository

The counts of real mail are a file on their owner's machine. A row holds how
often each sign and each word bucket appears in one email, and the right
answer. It holds no text, sender or subject. The fit reads the rows and adds
them to the invented emails.

The counts keep only ordinary words. A word counts when at least 20 sender
domains in that mail use it, and it is either in the invented emails or a
word that public word-frequency lists know and that people write in small
letters. Names, addresses, order numbers and words that few senders use are
dropped before the count. What ships is one small
weight for each of 131,072 buckets, so a weight belongs to every word that
shares its bucket.

Use the same two rules for any other real mail: keep the counts file out of
the repository, and drop every word that is not ordinary or that few senders use.

## The emails

Every email in this folder is invented. No real mail is here, and none may be
added.

| Folder | Holds | Used for |
|---|---|---|
| `emails/full/` | whole messages with realistic headers, one file per author | the fit, and cross-validation |
| `emails/text/` | short texts with a sender and a subject | the fit |
| `emails/held-out/` | whole messages by an author who saw neither the rules nor the other files | the floors in `tests/held_out.rs` and in mxr's `tests/mode_bench.rs` |

The right answers follow [label-policy.md](label-policy.md). The authors did
not see the classifier.

Never fit on `emails/held-out/`, and do not read it while you change the
judge. When its score falls behind cross-validation, the judge learned these
authors and not mail. Get emails from a new author; do not tune to the file.

`starting-weights.json` holds the weight each sign starts from. The fit moves
a weight away from its start only when the emails give a reason, so a sign
that few emails carry stays close to common sense.
