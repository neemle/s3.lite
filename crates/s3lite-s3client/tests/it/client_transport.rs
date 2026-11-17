//! `Options.Transport` (a `RoundTripper`) is honoured: every request of the client goes through it. It used to be
//! dropped on the floor, so the FTP/SFTP gateways' `X-Forwarded-For` wrapper never ran.
use crate::common::*;
use crate::fake::Resp;
use s3lite_kernel::domain::kernel::roundtrip::{reqBody, RoundTripper};
use s3lite_s3client::{credentials, Options};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Adds one header to every request and delegates to the stock transport; counts the round trips.
struct Tagging {
    inner: Arc<dyn RoundTripper>,
    calls: Arc<AtomicUsize>,
}

#[async_trait::async_trait]
impl RoundTripper for Tagging {
    async fn RoundTripStreaming(&self, mut r: http::Request<reqBody>) -> anyhow::Result<http::Response<reqBody>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        r.headers_mut().insert("x-forwarded-for", http::HeaderValue::from_static("203.0.113.7"));
        self.inner.RoundTripStreaming(r).await
    }
}

fn tagging() -> (Arc<dyn RoundTripper>, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let inner: Arc<dyn RoundTripper> = Arc::new(reqwest::Client::new());
    (Arc::new(Tagging { inner, calls: calls.clone() }), calls)
}

#[tokio::test]
async fn a_transport_in_the_options_sees_every_request() {
    let fake = constant(Resp::ok()).await;
    let (tr, calls) = tagging();
    let o = Options::<Option<Arc<dyn RoundTripper>>> {
        Creds: credentials::NewStaticV4(AK, SK, ""),
        Region: "us-east-1".into(),
        Transport: Some(tr),
        ..Default::default()
    };
    let c = s3lite_s3client::New(&fake.host(), o).unwrap();
    c.BucketExists(&(), "bucket").await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(fake.last().header("x-forwarded-for"), Some("203.0.113.7"), "the wrapper's header reached the server");
}

#[tokio::test]
async fn a_transport_set_later_replaces_the_default_stack_and_none_restores_it() {
    let fake = constant(Resp::ok()).await;
    let c = client(&fake);
    c.BucketExists(&(), "bucket").await.unwrap();
    assert_eq!(fake.last().header("x-forwarded-for"), None);
    let (tr, calls) = tagging();
    c.SetCustomTransport(tr);
    c.BucketExists(&(), "bucket").await.unwrap();
    assert_eq!((calls.load(Ordering::SeqCst), fake.last().header("x-forwarded-for")), (1, Some("203.0.113.7")));
    c.SetCustomTransport(None::<Arc<dyn RoundTripper>>);
    c.BucketExists(&(), "bucket").await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1, "back on the own stack");
    assert_eq!(fake.last().header("x-forwarded-for"), None);
}

#[tokio::test]
async fn a_streaming_put_goes_through_the_transport_with_its_body() {
    let fake = constant(Resp::ok()).await;
    let (tr, calls) = tagging();
    let o = Options::<Option<Arc<dyn RoundTripper>>> {
        Creds: credentials::NewStaticV4(AK, SK, ""),
        Region: "us-east-1".into(),
        Transport: Some(tr),
        ..Default::default()
    };
    let c = s3lite_s3client::New(&fake.host(), o).unwrap();
    let data = vec![7u8; 300_000];
    let mut r = std::io::Cursor::new(data.clone());
    c.PutObject(&(), "bucket", "key", &mut r, data.len() as i64, Default::default()).await.unwrap();
    assert!(calls.load(Ordering::SeqCst) >= 1);
    let put = fake.requests().into_iter().find(|q| q.method == "PUT").expect("put");
    assert_eq!(put.header("x-forwarded-for"), Some("203.0.113.7"));
    assert!(!put.body.is_empty(), "the streamed body arrived");
}
