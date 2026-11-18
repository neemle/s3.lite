//! Retry policy, error response decoding and failing transports.
use crate::common::*;
use crate::fake::{Fake, Resp};
use s3lite_s3client::{credentials, is_network_or_host_down, MakeBucketOptions, Options, to_error_response};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;

#[tokio::test]
async fn throttling_is_retried_until_it_succeeds() {
    let n = Arc::new(AtomicI32::new(0));
    let n2 = n.clone();
    let fake = Fake::start(move |_| if n2.fetch_add(1, Ordering::SeqCst) < 1 { Resp::error(503, "SlowDown", "slow down") } else { Resp::ok() }).await;
    let c = client(&fake);
    assert!(c.bucket_exists(&(), "bucket").await.unwrap());
    assert_eq!(fake.count(), 2);
}

#[tokio::test]
async fn retries_are_bounded_and_the_last_error_is_returned() {
    let fake = constant(Resp::error(500, "InternalError", "still broken")).await;
    let c = client_with(&fake, |o| o.max_retries = 3);
    let e = c.get_bucket_policy(&(), "bucket").await.unwrap_err();
    assert_eq!(to_error_response(&e).code, "InternalError");
    assert_eq!(fake.count(), 3);
    // plain status codes are retried by status
    for status in [408u16, 429, 499, 502, 504, 520] {
        let f = constant(Resp::new(status)).await;
        let e = client_with(&f, |o| o.max_retries = 2).bucket_exists(&(), "bucket").await.unwrap_err();
        assert_eq!(f.count(), 2, "status {status}");
        assert_eq!(to_error_response(&e).status_code, status as i32);
    }
}

#[tokio::test]
async fn client_errors_are_not_retried() {
    let fake = constant(Resp::error(403, "AccessDenied", "denied")).await;
    let c = client_with(&fake, |o| o.max_retries = 5);
    assert!(c.bucket_exists(&(), "bucket").await.is_err());
    assert_eq!(fake.count(), 1);
}

#[tokio::test]
async fn dropped_connections_are_retried() {
    let n = Arc::new(AtomicI32::new(0));
    let n2 = n.clone();
    let fake = Fake::start(move |_| if n2.fetch_add(1, Ordering::SeqCst) < 1 { Resp::hang_up() } else { Resp::ok() }).await;
    let c = client(&fake);
    assert!(c.bucket_exists(&(), "bucket").await.unwrap());
    assert_eq!(fake.count(), 2);
    let dead = constant(Resp::hang_up()).await;
    let e = client_with(&dead, |o| o.max_retries = 2).bucket_exists(&(), "bucket").await.unwrap_err();
    assert_eq!(dead.count(), 2, "{e}");
}

#[tokio::test]
async fn refused_connections_fail_immediately_and_read_as_network_errors() {
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let c = s3lite_s3client::new(&format!("127.0.0.1:{port}"), Options::<()> { creds: credentials::new_static_v4(AK, SK, ""), region: "us-east-1".into(), max_retries: 5, ..Default::default() }).unwrap();
    let t = std::time::Instant::now();
    let e = c.bucket_exists(&(), "bucket").await.unwrap_err();
    assert!(t.elapsed() < std::time::Duration::from_secs(3), "no retry sleeps for a refused connection");
    assert!(is_network_or_host_down(&e, false), "{e:#}");
    assert!(is_network_or_host_down(&e, true));
}

#[test]
fn network_error_classification() {
    let io = |k| anyhow::Error::new(std::io::Error::new(k, "x"));
    use std::io::ErrorKind::*;
    for k in [ConnectionRefused, ConnectionReset, ConnectionAborted, NotConnected, BrokenPipe, AddrNotAvailable] {
        assert!(is_network_or_host_down(&io(k), false), "{k:?}");
    }
    assert!(is_network_or_host_down(&io(TimedOut), false));
    assert!(!is_network_or_host_down(&io(TimedOut), true), "timeouts are expected");
    assert!(!is_network_or_host_down(&io(NotFound), false));
    for m in ["dial tcp 1.2.3.4: connection refused", "no such host", "read: connection reset by peer", "write: broken pipe", "network is unreachable", "no route to host", "lookup foo on 1.1.1.1"] {
        assert!(is_network_or_host_down(&anyhow::anyhow!(m), false), "{}", m);
    }
    assert!(is_network_or_host_down(&anyhow::anyhow!("i/o timeout"), false));
    assert!(!is_network_or_host_down(&anyhow::anyhow!("i/o timeout"), true));
    assert!(is_network_or_host_down(&anyhow::anyhow!("operation timed out"), false));
    assert!(!is_network_or_host_down(&anyhow::anyhow!("context canceled"), false));
    assert!(!is_network_or_host_down(&anyhow::anyhow!("context deadline exceeded: dial tcp"), false));
    assert!(!is_network_or_host_down(&anyhow::anyhow!("something else"), false));
}

#[tokio::test]
async fn region_mismatch_updates_the_cached_region_and_retries() {
    let fake = Fake::start(|r| {
        let auth = r.header("authorization").unwrap_or("");
        if r.has_query("location") {
            Resp::xml(200, "<LocationConstraint>us-east-1</LocationConstraint>")
        } else if auth.contains("/eu-west-1/") {
            Resp::ok()
        } else {
            Resp::xml(400, "<Error><Code>AuthorizationHeaderMalformed</Code><Message>wrong region</Message><Region>eu-west-1</Region></Error>")
        }
    })
    .await;
    let c = client_with(&fake, |o| o.region = String::new());
    c.get_bucket_policy(&(), "bucket").await.unwrap();
    let reqs = fake.requests();
    assert_eq!(reqs.len(), 3, "lookup, wrong region, right region");
    assert!(reqs[2].header("authorization").unwrap().contains("/eu-west-1/"));
    // the same mismatch twice is an error, not a loop
    let stubborn = constant(Resp::xml(400, "<Error><Code>InvalidRegion</Code><Message>x</Message><Region>eu-west-1</Region></Error>")).await;
    let e = client_with(&stubborn, |o| o.region = "us-east-1".into()).get_bucket_policy(&(), "bucket").await.unwrap_err();
    let er = to_error_response(&e);
    assert_eq!(er.code, "InvalidRegion");
    assert_eq!(er.message, "Region does not match, expecting region 'eu-west-1'.");
    assert_eq!(stubborn.count(), 1, "a fixed client region is never rewritten");
}

#[tokio::test]
async fn expired_tokens_force_a_credential_refresh() {
    struct Counting(Arc<AtomicI32>);
    impl credentials::Provider for Counting {
        fn retrieve(&self) -> anyhow::Result<credentials::Value> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(credentials::Value { access_key_id: AK.into(), secret_access_key: SK.into(), session_token: String::new(), signer_type: credentials::SIGNATURE_V4 })
        }
        fn is_expired(&self) -> bool {
            false
        }
    }
    let n = Arc::new(AtomicI32::new(0));
    let first = Arc::new(AtomicI32::new(0));
    let f2 = first.clone();
    let fake = Fake::start(move |_| if f2.fetch_add(1, Ordering::SeqCst) == 0 { Resp::error(400, "ExpiredToken", "token expired") } else { Resp::ok() }).await;
    let n2 = n.clone();
    let c = client_with(&fake, move |o| o.creds = credentials::new(Box::new(Counting(n2))));
    c.get_bucket_policy(&(), "bucket").await.unwrap();
    assert_eq!(n.load(Ordering::SeqCst), 2, "the credentials were retrieved again after ExpiredToken");
}

#[tokio::test]
async fn truncated_response_bodies_surface_as_errors() {
    let fake = constant(Resp { truncate: true, ..Resp::xml(200, "<ListAllMyBucketsResult>") }).await;
    assert!(client(&fake).list_buckets(&()).await.is_err());
    let hang = Fake::start(|r| if r.method == "PUT" { Resp::hang_up() } else { Resp::ok() }).await;
    let c = client_with(&hang, |o| o.max_retries = 1);
    assert!(c.make_bucket(&(), "bucket", MakeBucketOptions::default()).await.is_err());
}

#[tokio::test]
async fn no_retries_option_sends_the_request_once() {
    let fake = constant(Resp::error(500, "InternalError", "x")).await;
    let c = client_with(&fake, |o| o.max_retries = s3lite_s3client::NO_RETRIES);
    assert!(c.bucket_exists(&(), "bucket").await.is_err());
    assert_eq!(fake.count(), 1);
}
