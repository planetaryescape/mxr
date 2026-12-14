use crate::couriers;
use crate::values::pattern;
use mail_signs::{Page, Value};

/// What stands around a number that could be the tracking or order number.
pub(crate) fn observe(page: &Page<'_>, value: &Value) -> Vec<String> {
    let mut out = page.signs(value);
    out.push(format!("=p {}", pattern(&value.value)));
    let digits = value.value.bytes().filter(u8::is_ascii_digit).count();
    let letters = value.value.bytes().filter(u8::is_ascii_alphabetic).count();
    out.push(format!("=digits {digits}"));
    out.push(format!("=letters {}", letters.min(8)));
    out.push(format!(
        "=start {}",
        &value.value[..1.min(value.value.len())]
    ));
    if couriers::from_number(&value.value).is_some() {
        out.push("=known number".into());
    }
    out
}
