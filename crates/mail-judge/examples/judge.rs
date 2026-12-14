//! Judges the `.eml` files you name:
//! `cargo run -p mail-judge --example judge -- receipt.eml letter.eml`

use mail_judge::{judge, Email, Headers, Relationship, Text};
use mail_parser::MessageParser;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    for path in std::env::args().skip(1) {
        let raw = std::fs::read(&path)?;
        let message = MessageParser::default()
            .parse(&raw)
            .ok_or_else(|| format!("{path} is not an email"))?;
        let sender = message.from().and_then(|from| from.first());
        let only_html = message
            .text_body()
            .next()
            .is_none_or(|part| part.is_content_type("text", "html"));
        let names: Vec<_> = message
            .attachments()
            .filter_map(|part| part.attachment_name())
            .collect();
        let text = if only_html {
            Text::html(&message.body_html(0).unwrap_or_default())
        } else {
            Text::plain(&message.body_text(0).unwrap_or_default())
        };
        let verdict = judge(
            &Email {
                from_name: sender.and_then(|from| from.name()).unwrap_or_default(),
                from_address: sender.and_then(|from| from.address()).unwrap_or_default(),
                subject: message.subject().unwrap_or_default(),
                headers: &Headers::parse(&String::from_utf8_lossy(&raw)),
                text: &text,
                files: &names,
                ..Email::default()
            },
            &Relationship::default(),
        );
        println!("{path}");
        for placed in verdict.piles() {
            let reason = placed.reason.map_or("its wording", |reason| reason.text());
            let guess = if placed.sure { "" } else { " (a guess)" };
            println!("  {:?}: {reason}{guess}", placed.pile);
        }
    }
    Ok(())
}
