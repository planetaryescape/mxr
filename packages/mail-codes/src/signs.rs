use crate::pairs::wordlike;
use mail_signs::{Page, Value};

pub(crate) const BUCKETS: usize = 1 << 16;

fn visit_extra(text: &str, value: &Value, emit: &mut dyn FnMut(&str)) {
    let shape = value.shape;
    if matches!(shape, "upper" | "lower" | "letters" | "words") {
        let looks = match wordlike(&value.value) {
            ..-8 => "random",
            -8..-2 => "odd",
            -2..3 => "unclear",
            3..7 => "likely",
            _ => "word",
        };
        match looks {
            "random" => emit("=looks random"),
            "odd" => emit("=looks odd"),
            "unclear" => emit("=looks unclear"),
            "likely" => emit("=looks likely"),
            _ => emit("=looks word"),
        }
        emit(&format!("=looks {looks} {shape}"));
    }
    if shape == "mixed" {
        let plain: String = value.value.chars().filter(|c| *c != '-').collect();
        let letters = plain
            .bytes()
            .take_while(|byte| byte.is_ascii_alphabetic())
            .count();
        let trailing_digits = plain[letters..].bytes().all(|byte| byte.is_ascii_digit());
        if letters >= 5
            && trailing_digits
            && letters < plain.len()
            && wordlike(&plain[..letters]) >= 0
        {
            emit("=word+digits");
        }
    }
    let size = value.value.chars().filter(|c| *c != '-').count();
    if size == 4
        && ["19", "20"]
            .iter()
            .any(|start| value.value.starts_with(start))
    {
        emit("=year");
    }
    if matches!(shape, "upper" | "letters" | "lower")
        && text
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| word != value.value && word.eq_ignore_ascii_case(&value.value))
    {
        emit("=ordinary word");
    }
}

#[cfg(feature = "training")]
pub(crate) fn observe(page: &Page<'_>, text: &str, value: &Value) -> Vec<String> {
    let mut out = page.signs(value);
    visit_extra(text, value, &mut |sign| out.push(sign.to_owned()));
    out.sort_unstable();
    out.dedup();
    out
}

pub(crate) fn buckets(page: &Page<'_>, text: &str, value: &Value) -> Vec<usize> {
    page.sign_buckets(value, BUCKETS, |emit| visit_extra(text, value, emit))
}

#[cfg(feature = "training")]
pub(crate) fn bucket(sign: &str) -> usize {
    mail_signs::bucket(sign, BUCKETS)
}
