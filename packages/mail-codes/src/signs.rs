use crate::pairs::wordlike;
use mail_signs::{Page, Value};

pub(crate) const BUCKETS: usize = 1 << 16;

pub(crate) fn observe(page: &Page<'_>, text: &str, value: &Value) -> Vec<String> {
    let mut out = page.signs(value);
    let shape = value.shape;
    if matches!(shape, "upper" | "lower" | "letters" | "words") {
        let looks = match wordlike(&value.value) {
            ..-8 => "random",
            -8..-2 => "odd",
            -2..3 => "unclear",
            3..7 => "likely",
            _ => "word",
        };
        out.push(format!("=looks {looks}"));
        out.push(format!("=looks {looks} {shape}"));
    }
    let size = value.value.chars().filter(|c| *c != '-').count();
    if size == 4
        && ["19", "20"]
            .iter()
            .any(|start| value.value.starts_with(start))
    {
        out.push("=year".into());
    }
    if matches!(shape, "upper" | "letters" | "lower")
        && text
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| word != value.value && word.eq_ignore_ascii_case(&value.value))
    {
        out.push("=ordinary word".into());
    }
    out
}

pub(crate) fn bucket(sign: &str) -> usize {
    mail_signs::bucket(sign, BUCKETS)
}
