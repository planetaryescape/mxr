use mxr_protocol::RecordAmountData;
use mxr_todo::money::format_amount;

pub(super) fn amount_data(minor: i64, currency: &str) -> RecordAmountData {
    RecordAmountData {
        minor,
        currency: currency.to_string(),
        display: format_amount(minor, currency),
    }
}
