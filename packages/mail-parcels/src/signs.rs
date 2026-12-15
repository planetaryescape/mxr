use crate::couriers;
use crate::values::pattern;
use crate::weights::BUCKETS;
use mail_signs::{Page, Value};
use std::fmt::Write as _;

fn visit_extra(value: &Value, emit: &mut dyn FnMut(&str)) {
    let mut buf = String::with_capacity(32);
    let _ = write!(buf, "=p {}", pattern(&value.value));
    emit(&buf);
    let digits = value.value.bytes().filter(u8::is_ascii_digit).count();
    let letters = value.value.bytes().filter(u8::is_ascii_alphabetic).count();
    buf.clear();
    let _ = write!(buf, "=digits {digits}");
    emit(&buf);
    buf.clear();
    let _ = write!(buf, "=letters {}", letters.min(8));
    emit(&buf);
    buf.clear();
    let _ = write!(buf, "=start {}", &value.value[..1.min(value.value.len())]);
    emit(&buf);
    if couriers::is_tracking(&value.value) {
        emit("=known number");
    }
}

pub(crate) fn buckets(page: &Page<'_>, value: &Value) -> Vec<usize> {
    page.sign_buckets(value, BUCKETS, |emit| visit_extra(value, emit))
}
