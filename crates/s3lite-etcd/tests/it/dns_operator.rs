//! `internal::config::dns` operator store (Kubernetes operator webhook) against an in-process HTTP server.
use hmac::KeyInit as _;
use crate::gateway::Webhook;
use base64::Engine as _;
use hmac::{Hmac, Mac};
use s3lite_etcd::internal::config::dns::{
    self, authentication, ErrBucketConflict, ErrInvalidBucketName, OperatorDNS, root_c_as, SrvRecord,
};
use sha2::Sha512;
use std::sync::Arc;

fn url_b64(text: &str) -> Vec<u8> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(text.trim_end_matches('='))
        .unwrap()
}

#[tokio::test]
async fn put_posts_the_bucket_to_the_webhook_with_sorted_query_parameters() {
    let wh = Webhook::start().await;
    let operator_dns = dns::new_operator_dns(&wh.endpoint, vec![]).unwrap();
    operator_dns.put("photos").await.unwrap();
    let seen = wh.requests.lock().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0, "POST");
    assert_eq!(
        seen[0].1, "/webhook?bucket=photos&delete=false&x=1",
        "the existing query is kept, the keys are sorted"
    );
    assert_eq!(seen[0].2, None, "no credentials, no Authorization header");
}

#[tokio::test]
async fn delete_posts_with_the_delete_flag_set() {
    let wh = Webhook::start().await;
    let operator_dns = dns::new_operator_dns(&wh.endpoint, vec![]).unwrap();
    operator_dns.delete("photos").await.unwrap();
    assert_eq!(wh.requests.lock()[0].1, "/webhook?bucket=photos&delete=true&x=1");
}

#[tokio::test]
async fn credentials_become_an_hs512_bearer_token_signed_with_the_password() {
    let wh = Webhook::start().await;
    let operator_dns = dns::new_operator_dns(&wh.endpoint, vec![authentication("operator".into(), "s3cr3t".into())]).unwrap();
    operator_dns.put("b").await.unwrap();
    let auth = wh.requests.lock()[0].2.clone().expect("authorization header");
    let token = auth.strip_prefix("Bearer ").expect("bearer scheme");
    let parts: Vec<&str> = token.split('.').collect();
    assert_eq!(parts.len(), 3);
    let header: serde_json::Value = serde_json::from_slice(&url_b64(parts[0])).unwrap();
    assert_eq!(header["alg"], "HS512");
    assert_eq!(header["typ"], "JWT");
    let claims: serde_json::Value = serde_json::from_slice(&url_b64(parts[1])).unwrap();
    assert_eq!(claims["iss"], "operator");
    assert_eq!(claims["sub"], "S3LITE_DNS_WEBHOOK_ENDPOINT");
    let mut mac = Hmac::<Sha512>::new_from_slice(b"s3cr3t").unwrap();
    mac.update(format!("{}.{}", parts[0], parts[1]).as_bytes());
    assert_eq!(
        url_b64(parts[2]),
        mac.finalize().into_bytes().to_vec(),
        "the signature is HMAC-SHA512 over header.claims"
    );
}

#[tokio::test]
async fn the_token_expiry_is_fifteen_minutes_counted_in_nanoseconds_like_the_reference() {
    // The reference parity, pinned as a known quirk: `ExpiresAt: int64(15 * time.Minute)` is a duration in
    // nanoseconds used as a unix timestamp, so the token expires thousands of years from now. Changing it changes
    // what the operator sees.
    let wh = Webhook::start().await;
    let operator_dns = dns::new_operator_dns(&wh.endpoint, vec![authentication("u".into(), "p".into())]).unwrap();
    operator_dns.put("b").await.unwrap();
    let auth = wh.requests.lock()[0].2.clone().unwrap();
    let claims: serde_json::Value = serde_json::from_slice(&url_b64(auth.split('.').nth(1).unwrap())).unwrap();
    assert_eq!(claims["exp"], 15i64 * 60 * 1_000_000_000);
}

#[tokio::test]
async fn an_incomplete_credential_pair_sends_no_token() {
    let wh = Webhook::start().await;
    let operator_dns = dns::new_operator_dns(&wh.endpoint, vec![authentication("u".into(), String::new())]).unwrap();
    operator_dns.put("b").await.unwrap();
    assert_eq!(wh.requests.lock()[0].2, None);
}

#[tokio::test]
async fn a_conflict_answer_is_a_bucket_conflict_with_the_server_text() {
    let wh = Webhook::start().await;
    wh.set_reply(409, "bucket exists elsewhere");
    let operator_dns = dns::new_operator_dns(&wh.endpoint, vec![]).unwrap();
    let error = operator_dns.put("b").await.unwrap_err();
    assert!(s3lite_errkit::find::<_, ErrBucketConflict>(&error).is_some());
    assert_eq!(error.to_string(), "b bucket conflict error: bucket exists elsewhere");
}

#[tokio::test]
async fn an_invalid_bucket_name_answer_is_classified() {
    let wh = Webhook::start().await;
    wh.set_reply(400, "invalid bucket name");
    let operator_dns = dns::new_operator_dns(&wh.endpoint, vec![]).unwrap();
    let error = operator_dns.put("B!").await.unwrap_err();
    assert!(s3lite_errkit::find::<_, ErrInvalidBucketName>(&error).is_some(), "{error}");
}

#[tokio::test]
async fn any_other_failure_status_is_a_dns_error_with_status_and_body() {
    let wh = Webhook::start().await;
    wh.set_reply(500, "kaput");
    let operator_dns = dns::new_operator_dns(&wh.endpoint, vec![]).unwrap();
    let err = operator_dns.put("b").await.unwrap_err();
    assert!(s3lite_errkit::find::<_, dns::Error>(&err).is_some());
    assert_eq!(
        err.to_string(),
        "dns related error: service create for bucket b failed with status 500 Internal Server Error, error kaput"
    );
}

#[tokio::test]
async fn a_failed_delete_names_the_bucket_and_the_status() {
    let wh = Webhook::start().await;
    wh.set_reply(503, "");
    let operator_dns = dns::new_operator_dns(&wh.endpoint, vec![]).unwrap();
    let error = operator_dns.delete("b").await.unwrap_err().to_string();
    assert_eq!(
        error,
        "request to delete the service for bucket b, failed with status 503 Service Unavailable"
    );
}

#[tokio::test]
async fn an_unreachable_webhook_fails_put_and_delete() {
    let dead = crate::common::dead_endpoint() + "/webhook";
    let operator_dns = dns::new_operator_dns(&dead, vec![]).unwrap();
    // Put tries to clean up with a Delete, which fails as well: reported as a dns error of the bucket
    let err = operator_dns.put("b").await.unwrap_err();
    assert!(s3lite_errkit::find::<_, dns::Error>(&err).is_some(), "{err}");
    assert!(operator_dns.delete("b").await.is_err());
}

#[tokio::test]
async fn lookups_are_not_implemented_for_the_operator() {
    let wh = Webhook::start().await;
    let operator_dns = dns::new_operator_dns(&wh.endpoint, vec![]).unwrap();
    assert_eq!(operator_dns.get_value("b").await.unwrap_err().to_string(), dns::DnsError::NotImplemented.to_string());
    assert_eq!(operator_dns.list_all().await.unwrap_err().to_string(), dns::DnsError::NotImplemented.to_string());
    assert_eq!(
        operator_dns.delete_record(SrvRecord::default()).await.unwrap_err().to_string(),
        dns::DnsError::NotImplemented.to_string()
    );
    assert!(
        wh.requests.lock().is_empty(),
        "nothing is sent for the unimplemented calls"
    );
}

#[tokio::test]
async fn string_close_and_options_describe_the_store() {
    let wh = Webhook::start().await;
    let roots = Arc::new(rustls::RootCertStore::empty());
    let operator_dns = dns::new_operator_dns(&wh.endpoint, vec![root_c_as(roots)]).unwrap();
    assert_eq!(operator_dns.string(), "webhookDNS");
    operator_dns.close().await.unwrap();
    operator_dns.put("b").await.unwrap();
}

#[test]
fn the_constructor_needs_an_endpoint() {
    assert_eq!(
        dns::new_operator_dns("", vec![]).err().unwrap().to_string(),
        "invalid argument"
    );
}

#[test]
fn a_malformed_endpoint_is_reported_before_anything_is_sent() {
    let operator_dns = OperatorDNS {
        http_client: reqwest::Client::new(),
        endpoint: "not a url".into(),
        root_c_as: None,
        username: String::new(),
        password: String::new(),
    };
    assert!(operator_dns.endpoint("b", false).is_err());
}

#[tokio::test]
async fn put_with_a_malformed_endpoint_is_a_dns_error() {
    let operator_dns = dns::new_operator_dns("not a url", vec![]).unwrap();
    let err = operator_dns.put("b").await.unwrap_err();
    assert!(s3lite_errkit::find::<_, dns::Error>(&err).is_some(), "{err}");
    assert!(operator_dns.delete("b").await.is_err());
}

#[test]
fn new_error_classifies_by_message() {
    let invalid = dns::new_error("b", anyhow::anyhow!("xx invalid bucket name yy"));
    assert!(s3lite_errkit::find::<_, ErrInvalidBucketName>(&invalid).is_some());
    let plain = dns::new_error("b", anyhow::anyhow!("other"));
    assert!(s3lite_errkit::find::<_, dns::Error>(&plain).is_some());
    assert!(s3lite_errkit::find::<_, ErrInvalidBucketName>(&plain).is_none());
}

#[tokio::test]
async fn a_put_that_gets_no_answer_is_undone_and_reports_the_original_error() {
    let wh = Webhook::start().await;
    *wh.drop_next.lock() = 1;
    let operator_dns = dns::new_operator_dns(&wh.endpoint, vec![]).unwrap();
    let err = operator_dns.put("b").await.unwrap_err();
    assert!(!err.to_string().contains("failed with status"), "the removal worked, so its error is not the one reported: {err}");
    let seen = wh.requests.lock().clone();
    assert_eq!(seen.len(), 1, "the clean-up delete reached the server once: {seen:?}");
}

#[test]
fn a_client_builder_that_cannot_build_is_an_error() {
    // a TLS configuration of an unknown kind leaves the builder broken
    let broken = reqwest::Client::builder().use_preconfigured_tls(0u8);
    assert!(dns::new_operator_dns_with(broken, "http://operator:8080/webhook", vec![]).is_err());
    assert!(dns::new_operator_dns_with(reqwest::Client::builder(), "http://operator:8080/webhook", vec![]).is_ok());
}
