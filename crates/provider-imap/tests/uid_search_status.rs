#![expect(
    clippy::unwrap_used,
    reason = "tests unwrap fixture setup for direct failures"
)]

//! The production session's `uid_search` needs the tagged OK. async-imap's
//! own `uid_search` hands back the UIDs it has read when the server answers
//! NO or the connection ends, and a caller diffing against that answer would
//! take mail that is still there for removed.

use async_std::io::{ReadExt, WriteExt};
use async_std::net::TcpListener;
use mxr_provider_imap::config::ImapConfig;
use mxr_provider_imap::session::{ImapSession, ImapSessionFactory, RealImapSessionFactory};

/// Answers each command line with a tagged OK, except `UID SEARCH`: that gets
/// `* SEARCH 3 1 2 1`, then the tagged `ending`, or with `None` nothing more
/// and a closed connection. The client can send a line in more than one
/// write, so it answers whole lines only.
async fn spawn_bridge(ending: Option<&'static str>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    async_std::task::spawn(async move {
        let Ok((mut tcp, _)) = listener.accept().await else {
            return;
        };
        let _ = tcp.write_all(b"* OK bridge ready\r\n").await;
        let mut pending = String::new();
        let mut buf = [0u8; 512];
        while let Ok(n) = tcp.read(&mut buf).await {
            if n == 0 {
                break;
            }
            pending.push_str(&String::from_utf8_lossy(&buf[..n]));
            while let Some(end) = pending.find("\r\n") {
                let request: String = pending.drain(..end + 2).collect();
                let tag = request.split_whitespace().next().unwrap_or("a").to_string();
                if !request.contains("UID SEARCH") {
                    let _ = tcp.write_all(format!("{tag} OK done\r\n").as_bytes()).await;
                    continue;
                }
                let _ = tcp.write_all(b"* SEARCH 3 1 2 1\r\n").await;
                let Some(status) = ending else {
                    return;
                };
                let _ = tcp
                    .write_all(format!("{tag} {status}\r\n").as_bytes())
                    .await;
            }
        }
    });
    port
}

async fn session_against(ending: Option<&'static str>) -> Box<dyn ImapSession> {
    let port = spawn_bridge(ending).await;
    let config = ImapConfig::new(
        "127.0.0.1".into(),
        port,
        "user".into(),
        "mxr/test".into(),
        true,
        false,
    )
    .with_password("secret".into());
    RealImapSessionFactory::new(config)
        .create_session()
        .await
        .unwrap()
}

#[tokio::test]
async fn uid_search_returns_the_listed_uids_after_a_tagged_ok() {
    let mut session = session_against(Some("OK SEARCH completed")).await;

    let uids = session.uid_search("ALL").await.unwrap();

    assert_eq!(uids, vec![1, 2, 3]);
}

#[tokio::test]
async fn uid_search_fails_on_a_tagged_no_after_some_uids() {
    let mut session = session_against(Some("NO SEARCH cut short")).await;

    let result = session.uid_search("ALL").await;

    assert!(result.is_err(), "{result:?}");
}

#[tokio::test]
async fn uid_search_fails_when_the_connection_ends_before_the_tagged_reply() {
    let mut session = session_against(None).await;

    let result = session.uid_search("ALL").await;

    assert!(result.is_err(), "{result:?}");
}
