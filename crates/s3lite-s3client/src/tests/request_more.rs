//! Corner cases of the request machinery: expired tokens, fixed regions, readers that fail, kept response headers,
//! the IAM provider's environment decisions.
use crate::tests::common::{AK, SK, client, client_with, constant};
use super::fake::{Fake, Resp};
use crate::credentials::{self, Provider, Value};
use anyhow::anyhow;
use crate::pkg::credentials::{EKSIdentity, IAM, IamEnvironment};
use base64::Engine as _;
use crate::request::{read_some, to_object_info};
use crate::to_error_response;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;

const EMPTY_TAGS: &str = "<Tagging><TagSet></TagSet></Tagging>";

struct Counting {
    calls: Arc<AtomicI32>,
}

impl Provider for Counting {
    fn retrieve(&self) -> anyhow::Result<Value> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Value { access_key_id: AK.into(), secret_access_key: SK.into(), session_token: String::new() })
    }

    fn is_expired(&self) -> bool {
        false
    }
}

#[tokio::test]
async fn both_spellings_of_an_expired_token_expire_the_credentials() {
    for code in ["ExpiredToken", "ExpiredTokenException"] {
        let answers = Arc::new(AtomicI32::new(0));
        let seen = answers.clone();
        let fake = Fake::start(move |_| if seen.fetch_add(1, Ordering::SeqCst) == 0 { Resp::error(400, code, "expired") } else { Resp::xml(200, EMPTY_TAGS) }).await;
        let calls = Arc::new(AtomicI32::new(0));
        let c = client_with(&fake, |options| options.creds = credentials::new(Box::new(Counting { calls: calls.clone() })));
        c.get_object_tagging(&(), "bucket", "o", Default::default()).await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2, "{code}");
    }
}

#[tokio::test]
async fn a_client_with_a_fixed_region_does_not_follow_a_region_mismatch() {
    let fake = constant(Resp::xml(400, "<Error><Code>AuthorizationHeaderMalformed</Code><Message>wrong region</Message><Region>eu-west-1</Region></Error>")).await;
    let error = client(&fake).get_object_tagging(&(), "bucket", "o", Default::default()).await.unwrap_err();
    assert_eq!(to_error_response(&error).code, "AuthorizationHeaderMalformed");
    assert_eq!(fake.count(), 1);
}

struct Failing(std::io::ErrorKind);

impl tokio::io::AsyncRead for Failing {
    fn poll_read(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, _buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Err(std::io::Error::new(self.0, "failing reader")))
    }
}

#[tokio::test]
async fn reading_treats_an_unexpected_end_as_the_end_and_other_failures_as_errors() {
    let mut buffer = [0u8; 4];
    assert_eq!(read_some(&mut Failing(std::io::ErrorKind::UnexpectedEof), &mut buffer).await.unwrap(), 0);
    assert!(read_some(&mut Failing(std::io::ErrorKind::PermissionDenied), &mut buffer).await.is_err());
}

#[test]
fn headers_of_the_server_are_kept_in_the_metadata_of_an_object() {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert("x-minio-internal-thing", "1".parse().unwrap());
    headers.insert("x-unrelated", "2".parse().unwrap());
    headers.insert("content-type", "text/plain".parse().unwrap());
    headers.insert("x-amz-tagging", "a=1".parse().unwrap());
    let info = to_object_info("bucket", "o", &headers).unwrap();
    assert_eq!(info.user_tags["a"], "1");
    assert!(info.metadata.contains_key("X-Minio-Internal-Thing") && info.metadata.contains_key("Content-Type") && !info.metadata.contains_key("X-Unrelated"));
}

#[test]
fn the_iam_environment_names_its_endpoints() {
    assert_eq!(IAM::default().metadata_endpoint(), "http://169.254.169.254");
    let custom = IAM { endpoint: "http://metadata.local/".into(), ..Default::default() };
    assert_eq!(custom.metadata_endpoint(), "http://metadata.local");
    let none = IamEnvironment::default();
    let relative = IamEnvironment { container_relative_uri: Some("/x".into()), ..Default::default() };
    let full = IamEnvironment { container_full_uri: Some("http://h".into()), ..Default::default() };
    assert!(!none.has_container_endpoint() && relative.has_container_endpoint() && full.has_container_endpoint());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_web_identity_without_a_role_falls_back_to_the_container_endpoint() {
    let fake = Fake::start(|_| Resp::ok().body(br#"{"AccessKeyId":"CAK","SecretAccessKey":"CSK","Token":"CT","Expiration":"2099-01-01T00:00:00Z"}"#)).await;
    let environment = IamEnvironment { web_identity_token_file: "/some/token".into(), container_full_uri: Some(format!("http://{}/c", fake.host())), ..Default::default() };
    let value = IAM::default().retrieve_in(&environment).unwrap();
    assert_eq!(value.access_key_id, "CAK");
    // a credentials document with an empty code is a success
    let empty_code = Fake::start(|_| Resp::ok().body(br#"{"Code":"","AccessKeyId":"A","SecretAccessKey":"S","Expiration":"2099-01-01T00:00:00Z"}"#)).await;
    let environment = IamEnvironment { container_full_uri: Some(format!("http://{}/c", empty_code.host())), ..Default::default() };
    assert_eq!(IAM::default().retrieve_in(&environment).unwrap().access_key_id, "A");
}

fn sts_failure(status: u16, body: &'static str) -> anyhow::Error {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let fake = runtime.block_on(Fake::start(move |_| Resp::new(status).body(body.as_bytes())));
    let file = std::env::temp_dir().join(format!("s3client-sts-failure-{}-{status}", std::process::id()));
    std::fs::write(&file, "jwt").unwrap();
    let mut iam = IAM::web_identity(EKSIdentity { token_file: file.to_str().unwrap().to_string(), role_arn: "arn".into(), role_session_name: "s".into() });
    iam.endpoint = format!("http://{}", fake.host());
    let error = iam.retrieve_in(&IamEnvironment::default()).unwrap_err();
    std::fs::remove_file(&file).unwrap();
    error
}

#[test]
fn sts_documents_of_another_shape_are_read_as_far_as_they_go() {
    // an XML answer without an error element is reported by its status
    assert_eq!(to_error_response(&sts_failure(500, "<Other/>")).code, "500");
    // the credentials may sit deeper than the first child
    let nested = "<Response><Meta/><Result><Credentials><AccessKeyId>N</AccessKeyId><SecretAccessKey>S</SecretAccessKey><SessionToken>T</SessionToken><Expiration>2099-01-01T00:00:00Z</Expiration></Credentials></Result></Response>";
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let fake = runtime.block_on(Fake::start(move |_| Resp::ok().body(nested.as_bytes())));
    let file = std::env::temp_dir().join(format!("s3client-sts-nested-{}", std::process::id()));
    std::fs::write(&file, "jwt").unwrap();
    let mut iam = IAM::web_identity(EKSIdentity { token_file: file.to_str().unwrap().to_string(), role_arn: "arn".into(), role_session_name: "s".into() });
    iam.endpoint = format!("http://{}", fake.host());
    assert_eq!(iam.retrieve_in(&IamEnvironment::default()).unwrap().access_key_id, "N");
    std::fs::remove_file(&file).unwrap();
}
