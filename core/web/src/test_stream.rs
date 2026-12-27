use std::time::Duration;

pub(crate) async fn read_stream_until(stream: &mut reqwest::Response, expected: &str) -> String {
    let holds_whole_event = |text: &str| {
        text.split_once(expected)
            .is_some_and(|(_, rest)| rest.contains("\n\n"))
    };
    let mut read = Vec::new();
    let arrived = tokio::time::timeout(Duration::from_secs(2), async {
        while !holds_whole_event(&String::from_utf8_lossy(&read)) {
            match stream.chunk().await.unwrap() {
                Some(chunk) => read.extend_from_slice(&chunk),
                None => break,
            }
        }
    })
    .await;
    let text = String::from_utf8_lossy(&read).into_owned();
    assert!(
        arrived.is_ok() && holds_whole_event(&text),
        "expected {expected:?} within 2 seconds, read {text:?}"
    );
    text
}
