//! Request flows: bucket regions, region corrections, expired credentials, default ports, streaming bodies.
use crate::tests::common::{AK, SK, client, client_with, constant, rd};
use super::fake::{Fake, Resp};
use crate::credentials::{self, Provider, Value};
use anyhow::anyhow;
use crate::request::{ClientInner, new_http_client};
use base64::Engine as _;
use crate::{ClientOptions, ObjectUpload, Options, PutObjectOptions, URL};
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;

const EMPTY_TAGS: &str = "<Tagging><TagSet></TagSet></Tagging>";

fn authorization(request: &super::fake::Req) -> String {
    request.header("authorization").unwrap_or("").to_string()
}

fn inner(host: &str, tweak: impl FnOnce(&mut ClientOptions)) -> ClientInner {
    let mut options = ClientOptions { creds: credentials::new_static_v4(AK, SK, ""), ..Default::default() };
    tweak(&mut options);
    ClientInner::new(URL { scheme: "http".into(), host: host.into(), ..Default::default() }, options, new_http_client().unwrap())
}

#[tokio::test]
async fn the_region_of_a_bucket_is_decided_by_options_endpoint_cache_or_lookup() {
    // a fixed region wins, the service level has no bucket and uses the default
    assert_eq!(inner("h", |o| o.region = "eu-central-1".into()).bucket_region("b").await.unwrap(), "eu-central-1");
    assert_eq!(inner("h", |_| {}).bucket_region("").await.unwrap(), "us-east-1");
    // an Amazon endpoint names its region, the general endpoint needs a lookup
    assert_eq!(inner("s3.eu-west-1.amazonaws.com", |_| {}).bucket_region("b").await.unwrap(), "eu-west-1");
    assert_eq!(inner("s3.dualstack.us-west-2.amazonaws.com:443", |_| {}).bucket_region("b").await.unwrap(), "us-west-2");
    // lookups: the answer is cached; EU is the old name of eu-west-1; an empty or unreadable answer is the default region
    for (answer, region) in [("<LocationConstraint>ap-south-1</LocationConstraint>", "ap-south-1"), ("<LocationConstraint>EU</LocationConstraint>", "eu-west-1"), ("<LocationConstraint/>", "us-east-1"), ("not xml", "us-east-1")] {
        let fake = constant(Resp::ok().body(answer.as_bytes())).await;
        let client = inner(&fake.host(), |_| {});
        assert_eq!(client.bucket_region("bucket").await.unwrap(), region, "{answer}");
        assert_eq!(client.bucket_region("bucket").await.unwrap(), region);
        assert_eq!(fake.count(), 1, "cached");
    }
    // a failed lookup falls back to the default region, except for a missing bucket and a dead server
    let denied = constant(Resp::error(403, "AccessDenied", "no")).await;
    assert_eq!(inner(&denied.host(), |_| {}).bucket_region("bucket").await.unwrap(), "us-east-1");
    let missing = constant(Resp::error(404, "NoSuchBucket", "no")).await;
    assert_eq!(to_error_response(&inner(&missing.host(), |_| {}).bucket_region("bucket").await.unwrap_err()).code, "NoSuchBucket");
    let gone = constant(Resp::ok()).await;
    let host = gone.host();
    drop(gone);
    assert!(inner(&host, |_| {}).bucket_region("bucket").await.is_err(), "nothing listens there any more");
}

use crate::to_error_response;

#[test]
fn the_default_port_is_not_part_of_the_signed_host() {
    let plain = inner("h", |_| {});
    assert_eq!((plain.host_header("example.com:80"), plain.host_header("example.com:8080"), plain.host_header("example.com:443"), plain.host_header("example.com")), ("example.com".to_string(), "example.com:8080".to_string(), "example.com:443".to_string(), "example.com".to_string()));
    let tls = ClientInner::new(URL { scheme: "https".into(), host: "h".into(), ..Default::default() }, ClientOptions::default(), new_http_client().unwrap());
    assert_eq!((tls.host_header("example.com:443"), tls.host_header("example.com:80")), ("example.com".to_string(), "example.com:80".to_string()));
}

struct Expiring {
    calls: Arc<AtomicI32>,
}

impl Provider for Expiring {
    fn retrieve(&self) -> anyhow::Result<Value> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Value { access_key_id: AK.into(), secret_access_key: SK.into(), session_token: String::new() })
    }

    fn is_expired(&self) -> bool {
        false
    }
}

#[tokio::test]
async fn an_expired_token_expires_the_credentials_and_is_retried() {
    let answers = Arc::new(AtomicI32::new(0));
    let seen = answers.clone();
    let fake = Fake::start(move |_| if seen.fetch_add(1, Ordering::SeqCst) == 0 { Resp::error(400, "ExpiredToken", "expired") } else { Resp::xml(200, EMPTY_TAGS) }).await;
    let calls = Arc::new(AtomicI32::new(0));
    let c = client_with(&fake, |options| options.creds = credentials::new(Box::new(Expiring { calls: calls.clone() })));
    c.get_object_tagging(&(), "bucket", "o", Default::default()).await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 2, "the credentials were retrieved again after the failure");
    assert_eq!(fake.count(), 2);
}

#[tokio::test]
async fn a_region_mismatch_moves_the_cached_region_and_retries_for_free() {
    let fake = Fake::start(|request| {
        if request.has_query("location") {
            return Resp::xml(200, "<LocationConstraint>us-east-1</LocationConstraint>");
        }
        if authorization(request).contains("/eu-west-1/") {
            Resp::xml(200, EMPTY_TAGS)
        } else {
            Resp::xml(400, "<Error><Code>AuthorizationHeaderMalformed</Code><Message>wrong region</Message><Region>eu-west-1</Region></Error>")
        }
    })
    .await;
    let options = Options::<()> { creds: credentials::new_static_v4(AK, SK, ""), max_retries: 1, ..Default::default() };
    let c = crate::new(&fake.host(), options).unwrap();
    // one attempt only, and still the corrected request goes through
    c.get_object_tagging(&(), "bucket", "o", Default::default()).await.unwrap();
    let requests = fake.requests();
    assert_eq!(requests.len(), 3, "lookup, mismatch, corrected request");
    assert!(authorization(&requests[2]).contains("/eu-west-1/"));
    // the learned region is remembered
    c.get_object_tagging(&(), "bucket", "o", Default::default()).await.unwrap();
    assert!(authorization(&fake.last()).contains("/eu-west-1/"));
    assert_eq!(fake.count(), 4);
    // a mismatch error that names no region (or the same region again) is final
    let stubborn = Fake::start(|request| if request.has_query("location") { Resp::xml(200, "<LocationConstraint>us-east-1</LocationConstraint>") } else { Resp::xml(400, "<Error><Code>InvalidRegion</Code><Message>m</Message></Error>") }).await;
    let options = Options::<()> { creds: credentials::new_static_v4(AK, SK, ""), max_retries: 1, ..Default::default() };
    let error = crate::new(&stubborn.host(), options).unwrap().get_object_tagging(&(), "bucket", "o", Default::default()).await.unwrap_err();
    assert_eq!(to_error_response(&error).code, "InvalidRegion");
}

/// Serves an `https` endpoint from the plain http fake: the scheme of every request is changed on its way out.
struct Downgrade(Arc<dyn RoundTripper>);

#[async_trait::async_trait]
impl RoundTripper for Downgrade {
    async fn round_trip_streaming(&self, mut request: http::Request<ReqBody>) -> anyhow::Result<http::Response<ReqBody>> {
        let mut parts = request.uri().clone().into_parts();
        parts.scheme = Some(http::uri::Scheme::HTTP);
        *request.uri_mut() = http::Uri::from_parts(parts)?;
        self.0.round_trip_streaming(request).await
    }
}

fn secure_client(host: &str) -> crate::Client {
    let transport: Arc<dyn RoundTripper> = Arc::new(Downgrade(Arc::new(reqwest::Client::new())));
    let options = Options::<Option<Arc<dyn RoundTripper>>> { creds: credentials::new_static_v4(AK, SK, ""), region: "us-east-1".into(), secure: true, transport: Some(transport), ..Default::default() };
    crate::new(host, options).unwrap()
}

#[tokio::test]
async fn secure_clients_send_their_payloads_unsigned_and_unframed() {
    let s3 = super::memstore::MemS3::start().await;
    let c = secure_client(&s3.fake.host());
    assert_eq!(c.endpoint_url().scheme, "https");
    // a streamed upload is neither chunk signed nor hashed
    c.put_object(&(), ObjectUpload::new("bucket", "streamed", rd(b"streamed".to_vec()), 8), PutObjectOptions::default()).await.unwrap();
    let request = s3.fake.last();
    assert_eq!((request.header("x-amz-content-sha256"), request.header("content-encoding")), (Some("UNSIGNED-PAYLOAD"), None));
    assert_eq!(s3.get("bucket/streamed").unwrap(), b"streamed");
    // a buffered body is unsigned too, an empty one is hashed
    c.put_object(&(), ObjectUpload::new("bucket", "buffered", rd(b"buffered".to_vec()), 8), PutObjectOptions { send_content_md5: true, ..Default::default() }).await.unwrap();
    assert_eq!(s3.fake.last().header("x-amz-content-sha256"), Some("UNSIGNED-PAYLOAD"));
    assert!(c.stat_object(&(), "bucket", "buffered", Default::default()).await.is_ok());
    assert_eq!(s3.fake.last().header("x-amz-content-sha256"), Some(crate::signer::EMPTY_SHA256));
    let (info, error) = c.stat_object_partial(&(), "bucket", "buffered", Default::default()).await;
    assert!(error.is_none() && info.size == 8);
    assert_eq!(s3.fake.last().header("x-amz-content-sha256"), Some(crate::signer::EMPTY_SHA256));
}

#[tokio::test]
async fn a_request_that_cannot_be_built_fails_through_the_transport_too() {
    let c = secure_client("not a host");
    assert!(c.bucket_exists(&(), "bucket").await.is_err());
}

#[tokio::test]
async fn amazon_endpoints_without_a_region_in_their_name_look_the_region_up_once() {
    // the name of the endpoint says no region (a load balancer name, or the general endpoint): the cache decides
    for host in ["s3.amazonaws.com", "s3.elb.amazonaws.com"] {
        let client = inner(host, |_| {});
        client.bucket_loc.lock().insert("bucket".into(), "eu-north-1".into());
        assert_eq!(client.bucket_region("bucket").await.unwrap(), "eu-north-1", "{host}");
    }
}
