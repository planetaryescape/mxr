//! Grades the finder on invented emails that the fit never saw.

use mail_codes::find_code;
use serde::Deserialize;

#[derive(Deserialize)]
struct Item {
    id: String,
    kind: String,
    code: Option<String>,
    subject: String,
    text: String,
}

fn bare(code: &str) -> String {
    code.chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_lowercase()
}

#[test]
fn most_codes_are_found_and_almost_nothing_else_is_shown() {
    let emails = include_str!("held-out.jsonl");
    let (mut codes, mut right, mut wrong) = (0, 0, Vec::new());
    for line in emails.lines() {
        let item: Item =
            serde_json::from_str(line).expect("invariant: the file holds valid emails");
        let found = find_code(&item.subject, &[&item.text]).map(|found| found.code);
        let sign_in = item.kind == "s";
        codes += usize::from(sign_in);
        match (found, item.code) {
            (Some(found), Some(code)) if sign_in && bare(&found) == bare(&code) => right += 1,
            (Some(found), _) if item.kind != "a" => wrong.push((item.id, found)),
            _ => {}
        }
    }
    let found = 100 * right / codes;
    let true_when_shown = 100 * right / (right + wrong.len());
    println!("found {found}% of {codes}, right {true_when_shown}% of the time, wrong: {wrong:?}");
    assert!(found >= 75, "found {found}%");
    assert!(true_when_shown >= 97, "right {true_when_shown}%: {wrong:?}");
}
