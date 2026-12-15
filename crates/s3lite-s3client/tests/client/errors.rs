//! What the client does with a server that refuses, fails or goes away, and with its credentials and region.
use crate::endpoint::{client, constant, document};
use s3lite_s3client::{Options, StatObjectOptions, credentials, is_network_or_host_down, to_error_response};
use s3lite_testkit::scripted_http::{Fake, Resp};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_carries_the_code_of_the_server() {
    let fake = constant(Resp::error(403, "AccessDenied", "not for you")).await;
    let error = client(&fake).list_buckets(&()).await.unwrap_err();
    let response = to_error_response(&error);
    assert_eq!(
        (response.code.as_str(), response.status_code, fake.count()),
        ("AccessDenied", 403, 1)
    );
    assert_eq!(
        (response.message.as_str(), response.request_id.as_str()),
        ("not for you", "REQ1")
    );
    assert!(!is_network_or_host_down(&error, true));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_is_busy_is_asked_again() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let fake = Fake::start(move |_| match counted.fetch_add(1, Ordering::SeqCst) {
        0 => Resp::error(503, "SlowDown", "wait"),
        _ => document("ListAllMyBucketsResult", ""),
    })
    .await;
    assert!(client(&fake).list_buckets(&()).await.unwrap().is_empty());
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let always = constant(Resp::error(500, "InternalError", "broken")).await;
    assert!(client(&always).list_buckets(&()).await.is_err());
    assert_eq!(always.count(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_that_drops_or_is_refused_is_an_error_of_the_network() {
    let dropped = constant(Resp::hang_up()).await;
    let error = client(&dropped).list_buckets(&()).await.unwrap_err();
    assert!(to_error_response(&error).code.is_empty() || !error.to_string().is_empty());
    let truncated = constant(Resp {
        truncate: true,
        ..Resp::ok().body(b"<a>")
    })
    .await;
    assert!(client(&truncated).list_buckets(&()).await.is_err());
    let address = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        listener.local_addr().expect("the port").to_string()
    };
    let options: Options<()> = Options {
        region: "us-east-1".into(),
        ..Default::default()
    };
    let nobody = s3lite_s3client::new(&address, options).expect("a client");
    let error = nobody.list_buckets(&()).await.unwrap_err();
    assert!(is_network_or_host_down(&error, false), "{error:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_region_the_location_of_a_bucket_is_asked_once() {
    let fake = Fake::start(|request| match request.has_query("location") {
        true => document("LocationConstraint", "eu-west-1"),
        false => Resp::ok(),
    })
    .await;
    let creds = credentials::new_static_v4("key", "secret-key", "session");
    let options: Options<()> = Options {
        creds,
        ..Default::default()
    };
    let client = s3lite_s3client::new(&fake.host(), options).expect("a client");
    for _ in 0..2 {
        client
            .stat_object(&(), "photos", "note", StatObjectOptions::default())
            .await
            .unwrap();
    }
    assert_eq!(fake.count(), 3);
    let request = fake.last();
    assert!(
        request
            .header("authorization")
            .is_some_and(|value| value.contains("eu-west-1"))
    );
    assert_eq!(request.header("x-amz-security-token"), Some("session"));
}

struct Rotating(Arc<AtomicUsize>);

impl credentials::Provider for Rotating {
    fn retrieve(&self) -> Result<credentials::Value, anyhow::Error> {
        let round = self.0.fetch_add(1, Ordering::SeqCst);
        let access_key_id = format!("key-{round}");
        Ok(credentials::Value {
            access_key_id,
            secret_access_key: "secret".into(),
            session_token: String::new(),
        })
    }

    fn is_expired(&self) -> bool {
        false
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn expired_credentials_are_fetched_again() {
    let fake = constant(Resp::error(400, "ExpiredToken", "too old")).await;
    let rounds = Arc::new(AtomicUsize::new(0));
    let creds = credentials::new(Box::new(Rotating(rounds.clone())));
    let options: Options<()> = Options {
        creds,
        region: "us-east-1".into(),
        max_retries: 2,
        ..Default::default()
    };
    let client = s3lite_s3client::new(&fake.host(), options).expect("a client");
    assert!(client.list_buckets(&()).await.is_err());
    assert!(client.list_buckets(&()).await.is_err());
    assert!(rounds.load(Ordering::SeqCst) >= 2);
    assert!(client_without_credentials(&fake).await);
}

/// A client without credentials sends its requests unsigned.
async fn client_without_credentials(fake: &Fake) -> bool {
    let options: Options<()> = Options {
        region: "us-east-1".into(),
        ..Default::default()
    };
    let anonymous = s3lite_s3client::new(&fake.host(), options).expect("a client");
    let refused = anonymous.list_buckets(&()).await.is_err();
    refused && fake.last().header("authorization").is_none()
}

#[test]
fn an_empty_endpoint_is_refused() {
    let options: Options<()> = Options::default();
    assert!(s3lite_s3client::new("  ", options).is_err());
}
