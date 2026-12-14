use super::HandlerError;
use mxr_core::id::MessageId;

pub(super) fn item_key(message_id: &MessageId, idx: i64) -> String {
    format!("{message_id}:{idx}")
}

pub(super) fn parse_item_key(key: &str) -> Result<(MessageId, i64), HandlerError> {
    let invalid = || {
        HandlerError::InvalidRequest(format!(
            "\"{key}\" is not a newsletter item; items look like <message id>:<index>"
        ))
    };
    let (message, idx) = key.trim().rsplit_once(':').ok_or_else(invalid)?;
    let message_id: MessageId = message.parse().map_err(|_| invalid())?;
    let idx: i64 = idx.parse().map_err(|_| invalid())?;
    if idx < 0 {
        return Err(invalid());
    }
    Ok((message_id, idx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_keys_round_trip_and_reject_junk() {
        let id = MessageId::new();
        let key = item_key(&id, 3);
        assert_eq!(parse_item_key(&key).expect("parses"), (id, 3));
        for bad in [
            "",
            "nope",
            "abc:1",
            &format!("{}:-1", MessageId::new()),
            &format!("{}:x", MessageId::new()),
        ] {
            assert!(parse_item_key(bad).is_err(), "{bad}");
        }
    }
}
