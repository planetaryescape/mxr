use super::desk::{request, Fixture, ME};
use super::*;
use chrono::{Duration, Utc};
use mxr_core::id::{MessageId, ThreadId};
use mxr_core::types::{MessageBody, MessageDirection, MessageMetadata};
use mxr_protocol::OneTimeCodeData;

async fn mail(
    fx: &Fixture,
    from: &str,
    subject: &str,
    age: Duration,
    body: Option<&str>,
) -> MessageId {
    let mut envelope = fx.message(&ThreadId::new(), from, ME, age, None).await;
    envelope.subject = subject.to_string();
    envelope.date = Utc::now() - age;
    fx.store_envelope(&envelope, MessageDirection::Inbound)
        .await;
    if let Some(text) = body {
        add_body(fx, &envelope.id, text, None).await;
    }
    envelope.id
}

async fn add_body(fx: &Fixture, id: &MessageId, text: &str, html: Option<&str>) {
    fx.state
        .store
        .insert_body(&MessageBody {
            message_id: id.clone(),
            text_plain: Some(text.to_string()),
            text_html: html.map(str::to_string),
            attachments: vec![],
            fetched_at: Utc::now(),
            metadata: MessageMetadata::default(),
        })
        .await
        .unwrap();
}

async fn codes(fx: &Fixture) -> Vec<OneTimeCodeData> {
    match request(
        fx,
        Request::ListOneTimeCodes {
            account_id: None,
            limit: None,
        },
    )
    .await
    {
        ResponseData::OneTimeCodes { codes } => codes,
        other => panic!("expected OneTimeCodes, got {other:?}"),
    }
}

#[tokio::test]
async fn the_newest_code_comes_first_and_old_ones_are_expired() {
    let fx = Fixture::new().await;
    mail(
        &fx,
        "no-reply@acme.example",
        "Your verification code is 111111",
        Duration::minutes(40),
        None,
    )
    .await;
    mail(
        &fx,
        "verify@x.example",
        "222222 is your X verification code",
        Duration::minutes(2),
        None,
    )
    .await;
    let codes = codes(&fx).await;
    let listed: Vec<_> = codes.iter().map(|c| (c.code.as_str(), c.current)).collect();
    assert_eq!(listed, [("222222", true), ("111111", false)]);
    assert_eq!(codes[0].sender_email, "verify@x.example");
}

#[tokio::test]
async fn a_code_only_the_body_gives_is_found_and_a_promo_is_not() {
    let fx = Fixture::new().await;
    mail(
        &fx,
        "security@bank.example",
        "MFA Login Authentication",
        Duration::minutes(1),
        Some("Your one-time passcode is 882308. It is valid for 5 minutes."),
    )
    .await;
    mail(
        &fx,
        "deals@shop.example",
        "Your promo code is SAVE20NOW",
        Duration::minutes(1),
        None,
    )
    .await;
    let codes = codes(&fx).await;
    assert_eq!(codes.len(), 1, "{codes:?}");
    assert_eq!(codes[0].code, "882308");
    assert_eq!(
        codes[0].expires_at - codes[0].received_at,
        Duration::minutes(5)
    );
}

#[tokio::test]
async fn a_code_that_only_the_page_shows_is_found_with_its_lifetime() {
    let fx = Fixture::new().await;
    let id = mail(
        &fx,
        "hello@northside.example",
        "Sign in to Northside",
        Duration::minutes(1),
        None,
    )
    .await;
    add_body(
        &fx,
        &id,
        "Your email app cannot show this page.",
        Some("<p>Enter this to finish signing in:</p><h1>157 392</h1><p>It expires in 20 minutes.</p>"),
    )
    .await;
    let codes = codes(&fx).await;
    assert_eq!(codes.len(), 1, "{codes:?}");
    assert_eq!(codes[0].code, "157392");
    assert_eq!(
        codes[0].expires_at - codes[0].received_at,
        Duration::minutes(20)
    );
}

#[tokio::test]
async fn recorded_arrival_time_anchors_code_expiry_and_received_at() {
    let fx = Fixture::new().await;
    let id = mail(
        &fx,
        "security@bank.example",
        "Your verification code is 774411",
        Duration::minutes(25),
        Some("Use 774411 to sign in. It is valid for 5 minutes."),
    )
    .await;
    let arrived = Utc::now() - Duration::minutes(1);
    fx.state
        .store
        .record_message_arrival(
            &id,
            &fx.account,
            "security@bank.example",
            &mxr_core::ArrivalEvidence {
                received_at: Some(arrived),
                sender: mxr_core::SenderCheck::Verified {
                    host: "bank.example".into(),
                },
                is_live: true,
                message_fingerprint: Some("fp-code-arrival".into()),
            },
            true,
        )
        .await
        .unwrap();
    let codes = codes(&fx).await;
    assert_eq!(codes.len(), 1, "{codes:?}");
    assert_eq!(codes[0].code, "774411");
    assert!(codes[0].current);
    assert_eq!(codes[0].received_at.timestamp(), arrived.timestamp());
    assert_eq!(
        codes[0].expires_at - codes[0].received_at,
        Duration::minutes(5)
    );
}
