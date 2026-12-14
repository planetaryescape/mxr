use std::io::{BufRead, Write};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for line in std::io::stdin().lock().lines() {
        let row: serde_json::Value = serde_json::from_str(&line?)?;
        let field = |name: &str| row[name].as_str().unwrap_or_default();
        let found =
            mail_parcels::training::observe(field("sender"), field("subject"), field("text"));
        serde_json::to_writer(&mut out, &(found.email, found.numbers, found.times))?;
        out.write_all(b"\n")?;
    }
    out.flush()?;
    Ok(())
}
