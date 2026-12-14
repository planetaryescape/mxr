use std::io::{BufRead, Write};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for line in std::io::stdin().lock().lines() {
        let row: serde_json::Value = serde_json::from_str(&line?)?;
        let field = |name: &str| row[name].as_str().unwrap_or_default().to_owned();
        let found: Vec<_> = mail_codes::training::candidates(&field("subject"), &field("text"))
            .into_iter()
            .map(|(code, signs)| {
                let places: Vec<_> = signs
                    .iter()
                    .map(|sign| mail_codes::training::bucket(sign))
                    .collect();
                (code, places)
            })
            .collect();
        serde_json::to_writer(&mut out, &found)?;
        out.write_all(b"\n")?;
    }
    out.flush()?;
    Ok(())
}
