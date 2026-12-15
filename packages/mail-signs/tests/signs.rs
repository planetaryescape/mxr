use mail_signs::{opening, words, Lexicon, Page, Value};
use std::sync::LazyLock;

static PHRASES: LazyLock<Lexicon> = LazyLock::new(|| {
    Lexicon::new(
        &[
            ("order", &["order number", "bestellnummer", "注文番号"]),
            ("pay", &["pay*"]),
            ("phone", &["call us"]),
        ],
        &["order", "phone"],
    )
});

fn named(text: &str) -> Vec<&'static str> {
    PHRASES.names(PHRASES.read(text).cues).collect()
}

fn value(text: &str, value: &str) -> Value {
    let at = text.find(value).expect("the value is in the text");
    Value {
        at: at..at + value.len(),
        value: value.into(),
        shape: "digits",
        spread: false,
    }
}

#[test]
fn a_phrase_matches_whole_words_in_any_case() {
    assert_eq!(named("Your ORDER, number: 5"), ["order"]);
    assert_eq!(named("reorder numbering"), [""; 0]);
    assert_eq!(named("Payment due"), ["pay"]);
    assert_eq!(named("ご注文番号は12です"), ["order"]);
}

#[test]
fn the_nearest_name_is_the_last_one_before_the_value() {
    let found = PHRASES.read("order number 12 or call us on");
    assert_eq!(found.nearest, Some("phone"));
}

#[test]
fn a_value_alone_on_its_line_takes_its_name_from_the_line_above() {
    let text = "Hello\nOrder number\n48210\nThanks";
    let page = Page::new(&PHRASES, text, 5, vec![value(text, "48210")]);
    let signs = page.signs(&page.values[0]);
    for sign in [
        "=alone",
        "=near^ order",
        "=c^a order",
        "^ number",
        "_ thanks",
        "s hello",
    ] {
        assert!(
            signs.iter().any(|other| other == sign),
            "no {sign}: {signs:?}"
        );
    }
}

#[test]
fn a_value_in_the_subject_says_so() {
    let text = "Order number 48210\nThanks";
    let page = Page::new(&PHRASES, text, 18, vec![value(text, "48210")]);
    let signs = page.signs(&page.values[0]);
    assert!(signs.contains(&"=subject".to_string()));
    assert!(signs.contains(&"=near order".to_string()));
}

#[test]
fn every_number_is_the_same_word() {
    assert_eq!(
        words("It's £12 for 3: 注文"),
        ["it's", "£", "0", "for", "0", ":", "注", "文"]
    );
}

#[test]
fn words_keep_their_order_where_scripts_meet() {
    assert_eq!(words("Acmeのcode 12"), ["acme", "の", "code", "0"]);
}

#[test]
fn a_long_text_is_cut_before_the_number_that_the_limit_splits() {
    assert_eq!(opening("code 123456", 8), "code ");
    assert_eq!(opening("code 123-456", 9), "code ");
    assert_eq!(opening("code 123 456", 8), "code 123");
    assert_eq!(opening("code 123456", 11), "code 123456");
    assert_eq!(opening("確認コード", 2), "確認");
}

#[test]
fn sign_buckets_match_bucketed_signs_exactly() {
    let text = "Order number\n48210\nThanks";
    let page = Page::new(&PHRASES, text, 12, vec![value(text, "48210")]);
    let mut from_strings: Vec<usize> = page
        .signs(&page.values[0])
        .iter()
        .chain(["=extra".to_string()].iter())
        .map(|sign| mail_signs::bucket(sign, 65_536))
        .collect();
    from_strings.sort_unstable();
    let mut from_buckets = page.sign_buckets(&page.values[0], 65_536, |emit| emit("=extra"));
    from_buckets.sort_unstable();
    assert_eq!(from_buckets, from_strings);
}
