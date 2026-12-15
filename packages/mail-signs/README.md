# mail-signs

Describes what stands around a value in an email: its line, the words near it,
the phrases near it, and the other values on the page.

Use it to build a finder for one kind of value. Your crate says which pieces of
text could be the value. This crate gives the signs of each piece. A weight for
each sign then says which piece is the value. `mail-codes` finds sign-in codes
this way, and `mail-parcels` finds tracking and order numbers.

It calls no service, reads no clock and keeps no state.

## Use it

Add this line under `[dependencies]` in your Rust project's `Cargo.toml`.

```toml
mail-signs = "0.1"
```

```rust
use mail_signs::{bucket, Lexicon, Page, Value};
use std::sync::LazyLock;

static PHRASES: LazyLock<Lexicon> = LazyLock::new(|| {
    Lexicon::new(
        &[("invoice", &["invoice number", "facture n"]), ("money", &["total", "pay*"])],
        &["invoice"],
    )
});

let text = "Your bill\nInvoice number: 48210\nTotal: 48210 yen";
let at = text.find("48210").unwrap();
let value = Value {
    at: at..at + 5,
    value: "48210".into(),
    shape: "digits",
    spread: false,
};
let page = Page::new(&PHRASES, text, "Your bill".len(), vec![value]);
let signs = page.signs(&page.values[0]);

assert!(signs.contains(&"=near invoice".to_string()));
assert!(bucket(&signs[0], 1 << 16) < 1 << 16);
```

- **`Lexicon`** holds up to 32 named groups of phrases. Write each phrase in
  small letters. It matches whole words. `pay*` also matches "payment".
- **`Page`** takes the subject and the text as one string, and the place where
  the subject ends. Keep the line breaks.
- **`bucket`** gives the place of a sign in a table of weights.
- **`opening`** gives the first part of a long text and does not split a number.
- **`page_text`** gives the text that a reader sees in an HTML page, without
  hidden parts, styles and scripts.
- **`page_read`** returns that visible text alongside HTML structural cues
  (`links`, `has_unsubscribe_link`, `has_hidden_text`, `layout_tables` and
  `tracking_pixels`) in one pass.
- **`Page::sign_buckets`** hashes every sign directly into table buckets
  without allocating a `String` for each sign.

A change to a sign changes the table it belongs to. Fit the weights of every
crate that uses this one again after such a change.

## Check a fresh checkout

Install Git and stable Rust with Cargo. The [mail-judge](https://github.com/planetaryescape/mxr/tree/main/packages/mail-judge) classifier also uses this library.

```sh
git clone https://github.com/planetaryescape/mxr.git
cd mxr/packages/mail-signs
cargo test --locked --all-features
```

## Licence

MIT or Apache-2.0, at your choice.
