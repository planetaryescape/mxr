use super::*;
use crate::types::{self, Reply};

#[test]
fn a_new_operation_uses_the_protocol_defaults() {
    let built = |command: Command| {
        serde_json::to_value(mxr_protocol::Request::from(command)).expect("encode")
    };
    let defaulted = |json: serde_json::Value| {
        let request: mxr_protocol::Request = serde_json::from_value(json).expect("decode");
        serde_json::to_value(request).expect("encode")
    };

    assert_eq!(
        built(ListPlace::new(types::MailPlaceData::PaperTrail).into()),
        defaulted(serde_json::json!({"cmd": "ListPlace", "place": "paper_trail"}))
    );
    assert_eq!(
        built(GetDesk::new().into()),
        defaulted(serde_json::json!({"cmd": "GetDesk"}))
    );
    assert_eq!(
        built(ListTodos::new(types::TodoStateData::Open).into()),
        defaulted(serde_json::json!({"cmd": "ListTodos", "state": "open"}))
    );
}

#[test]
fn setters_accept_plain_values_for_optional_fields() {
    let account_id = types::AccountId::new();
    let search = Search::new("from:alice")
        .account_id(account_id.clone())
        .limit(5)
        .explain(true);
    assert_eq!(search.query, "from:alice");
    assert_eq!(search.account_id, Some(account_id));
    assert_eq!((search.limit, search.explain), (5, true));
}

#[test]
fn an_answer_to_another_operation_is_an_error() {
    assert_eq!(Count::decode(Reply::Count { count: 4 }).expect("count"), 4);
    assert!(matches!(
        Count::decode(Reply::Pong),
        Err(Error::UnexpectedReply { operation: "Count" })
    ));
}
