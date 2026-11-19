//! The periodic refresh of the IAM data: records another server stored arrive without a notification, a failing refresh
//! is counted and logged, and a restart of the system finds what was stored.
use crate::common::{ctx, user_request};
use crate::server::{Setup, TestServer};
use s3lite_services::admin_types::ACCOUNT_ENABLED;
use std::sync::atomic::Ordering;
use std::time::Duration;

const FRANK: &[u8] = br#"{"version":1,"credentials":{"accessKey":"frank","secretKey":"frank-secret-key","status":"on"},"updatedAt":"2026-01-01T00:00:00Z"}"#;

async fn eventually<F: Fn() -> bool>(what: &str, condition: F) {
    for _ in 0..200 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{what} did not happen within ten seconds");
}

async fn quick_refresh_server(tag: &str) -> TestServer {
    TestServer::start_with(tag, Setup { pools: 1, refresh_interval: Some(Duration::from_millis(100)), ..Default::default() }).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_record_stored_behind_the_back_of_the_cache_arrives_with_the_next_refresh() {
    let server = quick_refresh_server("refresh-arrives").await;
    let iam = server.iam();
    let meta = server.app.rt.sys_dirs().meta().to_string();
    server.put_object(&meta, "config/iam/users/frank/identity.json", FRANK).await;
    let probe = ctx();
    for _ in 0..200 {
        if iam.list_users(&probe).await.unwrap().contains_key("frank") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(iam.list_users(&probe).await.unwrap()["frank"].status, ACCOUNT_ENABLED);
    assert!(iam.total_refresh_successes.load(Ordering::SeqCst) >= 2, "the refresh ran more than once");
    assert!(iam.last_refresh_time_unix_nano.load(Ordering::SeqCst) > 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refresh_that_fails_is_counted_and_the_cache_stays() {
    let server = quick_refresh_server("refresh-fails").await;
    let iam = server.iam();
    iam.create_user(&ctx(), "alice", user_request("alice-secret-key")).await.unwrap();
    let meta = server.app.rt.sys_dirs().meta().to_string();
    server.put_object(&meta, "config/iam/users/zed/identity.json", b"{not json").await;
    eventually("a refresh fails", || iam.total_refresh_failures.load(Ordering::SeqCst) >= 1).await;
    assert!(iam.list_users(&ctx()).await.unwrap().contains_key("alice"), "the users loaded before stay in the cache");
}
