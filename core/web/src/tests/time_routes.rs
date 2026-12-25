//! Bridge tests for natural-language time: the preview route forwards to
//! `ResolveTime`, and snooze stores exactly the instant the preview chose.

use super::*;
use std::sync::{Arc, Mutex};

async fn serve(socket_path: PathBuf) -> std::net::SocketAddr {
    bind_and_serve(
        std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        0,
        WebServerConfig::new(socket_path, TEST_AUTH_TOKEN.into()),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn time_resolve_forwards_input_and_now_and_passes_the_payload_through() {
    let temp = TempDir::new().unwrap();
    let socket_path = temp.path().join("mxr.sock");
    let seen = Arc::new(Mutex::new(Vec::<Request>::new()));
    let seen_for_ipc = seen.clone();
    let _ipc = spawn_fake_ipc_server(
        &socket_path,
        move |request| {
            let Request::ResolveTime { input, now, .. } = &request else {
                return Some(Response::error("unexpected request"));
            };
            let now = now
                .unwrap()
                .with_timezone(&chrono::FixedOffset::east_opt(0).unwrap());
            let result = mxr_core::natural_time::resolve_time(
                input,
                &now,
                &mxr_core::natural_time::TimePrefs::default(),
            );
            seen_for_ipc.lock().unwrap().push(request.clone());
            Some(Response::Ok {
                data: ResponseData::resolved_time(input, result),
            })
        },
        None,
    )
    .await;
    let addr = serve(socket_path).await;
    let client = test_http_client();

    let json: serde_json::Value = client
        .get(format!(
            "http://{addr}/api/v1/mail/time/resolve?input=fri%203&now=2024-05-07T14:00:00Z"
        ))
        .bearer_auth(TEST_AUTH_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(json["kind"], "ResolvedTime");
    assert_eq!(json["resolution"]["at"], "2024-05-10T15:00:00Z");
    assert_eq!(json["resolution"]["choices"][1]["label"], "03:00");
    assert_eq!(json["resolution"]["spans"][0]["end"], 5);
    assert!(json["error"].is_null());

    let json: serde_json::Value = client
        .get(format!(
            "http://{addr}/api/v1/mail/time/resolve?input=frday&now=2024-05-07T14:00:00Z&time_zone=Europe/London"
        ))
        .bearer_auth(TEST_AUTH_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(json["resolution"].is_null());
    assert_eq!(json["error"]["kind"], "unrecognized");
    assert_eq!(json["error"]["token"], "frday");

    let seen = seen.lock().unwrap();
    assert!(matches!(
        &seen[1],
        Request::ResolveTime { time_zone: Some(zone), .. } if zone == "Europe/London"
    ));
    assert!(matches!(
        &seen[0],
        Request::ResolveTime { input, now: Some(_), time_zone: None } if input == "fri 3"
    ));
}

async fn preset_names(now: &'static str) -> Vec<String> {
    let temp = TempDir::new().unwrap();
    let socket_path = temp.path().join("mxr.sock");
    let _ipc = spawn_fake_ipc_server(
        &socket_path,
        move |request| {
            let Request::ResolveTime { input, .. } = &request else {
                return Some(Response::error("unexpected request"));
            };
            let result = mxr_core::natural_time::resolve_time(
                input,
                &chrono::DateTime::parse_from_rfc3339(now).unwrap(),
                &mxr_core::natural_time::TimePrefs::default(),
            );
            Some(Response::Ok {
                data: ResponseData::resolved_time(input, result),
            })
        },
        None,
    )
    .await;
    let addr = serve(socket_path).await;
    let json: serde_json::Value = test_http_client()
        .get(format!("http://{addr}/api/v1/mail/actions/snooze/presets"))
        .bearer_auth(TEST_AUTH_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    json["presets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|preset| preset["id"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn snooze_offers_each_day_once() {
    assert_eq!(
        preset_names("2026-12-23T10:00:00Z").await,
        ["tomorrow", "tonight", "weekend", "monday"]
    );
    assert_eq!(
        preset_names("2026-12-25T10:00:00Z").await,
        ["tomorrow", "tonight", "monday"]
    );
    assert_eq!(
        preset_names("2026-12-22T10:00:00Z").await,
        ["tomorrow", "tonight", "weekend", "monday", "in_3_days"]
    );
}
