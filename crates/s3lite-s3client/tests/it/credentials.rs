//! `pkg::credentials`: caching `Credentials`, static / env / chain providers and the network
//! providers (STS flavours, IAM) against the scripted endpoint.
use s3lite_time::Timestamp;
use crate::fake::{Fake, Resp};
use s3lite_s3client::credentials::*;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

/// Environment variables are process wide: tests that touch them take this lock.
static ENV: Mutex<()> = Mutex::new(());

fn env_guard() -> std::sync::MutexGuard<'static, ()> {
    ENV.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

const VARS: [&str; 14] = [
    "AWS_ACCESS_KEY_ID",
    "AWS_ACCESS_KEY",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_SECRET_KEY",
    "AWS_SESSION_TOKEN",
    "S3LITE_ROOT_USER",
    "S3LITE_ACCESS_KEY",
    "S3LITE_ROOT_PASSWORD",
    "S3LITE_SECRET_KEY",
    "AWS_REGION",
    "AWS_WEB_IDENTITY_TOKEN_FILE",
    "AWS_ROLE_ARN",
    "AWS_ROLE_SESSION_NAME",
    "AWS_CONTAINER_CREDENTIALS_RELATIVE_URI",
];
const VARS2: [&str; 4] = ["AWS_CONTAINER_CREDENTIALS_FULL_URI", "AWS_CONTAINER_AUTHORIZATION_TOKEN", "AWS_CONTAINER_AUTHORIZATION_TOKEN_FILE", "S3LITE_NEVER_SET"];

fn clear_env() {
    for v in VARS.iter().chain(VARS2.iter()) {
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::remove_var(v) };
    }
}

fn sts_body(root: &str) -> String {
    format!(
        "<{root}Response><{root}Result><Credentials><AccessKeyId>STSAK</AccessKeyId><SecretAccessKey>STSSK</SecretAccessKey><SessionToken>STSTOK</SessionToken><Expiration>2099-01-01T00:00:00Z</Expiration></Credentials></{root}Result></{root}Response>"
    )
}

fn json_body() -> String {
    r#"{"Code":"Success","AccessKeyId":"IAMAK","SecretAccessKey":"IAMSK","Token":"IAMTOK","Expiration":"2099-01-01T00:00:00Z"}"#.to_string()
}

#[test]
fn signature_types_classify_themselves() {
    assert!(SIGNATURE_V2.is_v2() && !SIGNATURE_V4.is_v2());
    assert!(SIGNATURE_V4.is_v4() && SIGNATURE_DEFAULT.is_v4() && !SIGNATURE_V2.is_v4());
    assert!(SIGNATURE_V4_STREAMING.is_streaming_v4() && !SIGNATURE_V4.is_streaming_v4());
    assert!(SIGNATURE_ANONYMOUS.is_anonymous() && !SIGNATURE_V4.is_anonymous());
}

#[test]
fn static_credentials_are_cached_and_anonymous_without_keys() {
    let c = new_static_v4("AK", "SK", "TOK");
    let v = c.get_value().unwrap();
    assert_eq!((v.access_key_id.as_str(), v.secret_access_key.as_str(), v.session_token.as_str()), ("AK", "SK", "TOK"));
    assert_eq!(v.signer_type, SIGNATURE_V4);
    assert!(!c.is_expired() || c.get_value().is_ok());
    c.expire();
    assert!(c.is_expired());
    assert_eq!(c.get_value().unwrap(), v);
    assert!(!c.is_expired());
    assert_eq!(c.get_with_context(&()).unwrap(), v);
    assert_eq!(new_static_v2("AK", "SK", "").get_value().unwrap().signer_type, SIGNATURE_V2);
    let anon = new_static_v4("", "", "").get_value().unwrap();
    assert_eq!(anon.signer_type, SIGNATURE_ANONYMOUS);
    assert_eq!(anon.access_key_id, "");
    assert_eq!(new_static("AK", "SK", "", SIGNATURE_V4_STREAMING).get_value().unwrap().signer_type, SIGNATURE_V4_STREAMING);
    // the default Credentials has no provider
    let none = Credentials::default();
    assert_eq!(none.get_value().unwrap(), Value::default());
    none.expire();
    assert!(!none.is_expired());
    assert_eq!(format!("{c:?}"), "Credentials{..}");
}

struct Counting {
    calls: Arc<AtomicI32>,
    expired: Arc<AtomicI32>,
    fail_from: i32,
}

impl Provider for Counting {
    fn retrieve(&self) -> anyhow::Result<Value> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        if self.fail_from > 0 && n >= self.fail_from {
            return Err(anyhow::anyhow!("retrieve failed on call {n}"));
        }
        Ok(Value { access_key_id: format!("AK{n}"), secret_access_key: "SK".into(), ..Default::default() })
    }

    fn is_expired(&self) -> bool {
        self.expired.load(Ordering::SeqCst) > 0
    }
}

#[test]
fn provider_is_retrieved_again_only_after_expiry_and_errors_surface() {
    let (calls, expired) = (Arc::new(AtomicI32::new(0)), Arc::new(AtomicI32::new(0)));
    let c = new(Box::new(Counting { calls: calls.clone(), expired: expired.clone(), fail_from: 3 }));
    assert!(c.is_expired(), "never retrieved");
    assert_eq!(c.get_value().unwrap().access_key_id, "AK1");
    assert_eq!(c.get_value().unwrap().access_key_id, "AK1");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    expired.store(1, Ordering::SeqCst);
    assert!(c.is_expired());
    assert_eq!(c.get_value().unwrap().access_key_id, "AK2");
    let error = c.get_value().unwrap_err();
    assert_eq!(error.to_string(), "retrieve failed on call 3");
}

#[test]
fn expiry_window_scales_the_remaining_lifetime() {
    let e = Expiry::default();
    assert!(e.is_expired(), "unset expiry is expired");
    let now = Timestamp::now();
    e.set_expiration(now + chrono::Duration::hours(10), 0.8);
    assert!(!e.is_expired());
    let copy = e.clone();
    assert!(!copy.is_expired());
    e.set_expiration(now - std::time::Duration::from_secs(3600), 0.8);
    assert!(e.is_expired());
    assert!(!copy.is_expired(), "clone is independent");
    let _ = format!("{copy:?}");
}

fn assume_role_opts() -> STSAssumeRoleOptions {
    STSAssumeRoleOptions {
        access_key: "AK".into(),
        secret_key: "SK".into(),
        location: "eu-west-1".into(),
        duration_seconds: 900,
        policy: "{}".into(),
        role_arn: "arn:role".into(),
        role_session_name: "sess".into(),
        external_id: "ext".into(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn assume_role_posts_a_signed_form_and_parses_credentials() {
    let fake = Fake::start(|_| Resp::xml(200, &sts_body("AssumeRole"))).await;
    let endpoint = format!("http://{}", fake.host());
    let c = new_sts_assume_role(&endpoint, assume_role_opts()).unwrap();
    let v = c.get_value().unwrap();
    assert_eq!((v.access_key_id.as_str(), v.secret_access_key.as_str(), v.session_token.as_str()), ("STSAK", "STSSK", "STSTOK"));
    assert!(!c.is_expired());
    let r = fake.last();
    assert_eq!(r.method, "POST");
    let auth = r.header("authorization").unwrap();
    assert!(auth.starts_with("AWS4-HMAC-SHA256 Credential=AK/") && auth.contains("/eu-west-1/sts/aws4_request"), "{}", auth);
    let body = r.body_str();
    for part in ["Action=AssumeRole", "Version=2011-06-15", "DurationSeconds=900", "Policy=%7B%7D", "RoleArn=arn%3Arole", "RoleSessionName=sess", "ExternalId=ext"] {
        assert!(body.contains(part), "{part} in {body}");
    }
    // defaults: no optional fields, default duration and region
    let c = new_sts_assume_role(&endpoint, STSAssumeRoleOptions { access_key: "AK".into(), secret_key: "SK".into(), ..Default::default() }).unwrap();
    c.get_value().unwrap();
    assert!(fake.last().body_str().contains("DurationSeconds=3600"));
    assert!(fake.last().header("authorization").unwrap().contains("/us-east-1/sts/"));
    assert!(!fake.last().body_str().contains("Policy"));
}

#[test]
fn assume_role_validates_its_arguments() {
    assert_eq!(new_sts_assume_role("", assume_role_opts()).unwrap_err().to_string(), "STS endpoint cannot be empty");
    let no_keys = new_sts_assume_role("http://x", STSAssumeRoleOptions::default()).unwrap_err();
    assert_eq!(no_keys.to_string(), "AssumeRole credentials access/secret key is mandatory");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sts_errors_are_decoded_into_error_responses() {
    let fake = Fake::start(|r| match r.q("n") {
        Some("xml") => Resp::xml(403, "<ErrorResponse><Error><Code>AccessDenied</Code><Message>nope</Message></Error><RequestId>R9</RequestId></ErrorResponse>"),
        Some("bare") => Resp::xml(400, "<Error><Code>Bare</Code><Message>m</Message></Error>"),
        _ => Resp::new(500).body(b"plain failure"),
    })
    .await;
    let base = format!("http://{}", fake.host());
    let c = new_sts_assume_role(&format!("{base}/?n=xml"), assume_role_opts()).unwrap();
    let e = c.get_value().unwrap_err();
    let er = s3lite_errkit::find::<_, ErrorResponse>(&e).expect("ErrorResponse");
    assert_eq!((er.code.as_str(), er.message.as_str(), er.request_id.as_str(), er.status_code), ("AccessDenied", "nope", "R9", 403));
    assert_eq!(er.to_string(), "nope");
    let c = new_sts_assume_role(&format!("{base}/?n=bare"), assume_role_opts()).unwrap();
    assert_eq!(s3lite_errkit::find::<_, ErrorResponse>(&c.get_value().unwrap_err()).unwrap().code, "Bare");
    let c = new_sts_assume_role(&format!("{base}/?n=other"), assume_role_opts()).unwrap();
    let e = c.get_value().unwrap_err();
    let er = s3lite_errkit::find::<_, ErrorResponse>(&e).unwrap();
    assert_eq!((er.code.as_str(), er.message.as_str()), ("500", "plain failure"));
    // a 200 without a Credentials element is an error too
    let empty = Fake::start(|_| Resp::xml(200, "<AssumeRoleResponse/>")).await;
    let c = new_sts_assume_role(&format!("http://{}", empty.host()), assume_role_opts()).unwrap();
    assert_eq!(c.get_value().unwrap_err().to_string(), "STS response without Credentials");
    let garbage = Fake::start(|_| Resp::new(200).body(b"<<<")).await;
    let c = new_sts_assume_role(&format!("http://{}", garbage.host()), assume_role_opts()).unwrap();
    assert!(c.get_value().is_err());
    // unreachable endpoint
    let gone = Fake::start(|_| Resp::ok()).await;
    let url = format!("http://{}", gone.host());
    drop(gone);
    assert!(new_sts_assume_role(&url, assume_role_opts()).unwrap().get_value().is_err());
    assert!(new_sts_assume_role("not a url", assume_role_opts()).unwrap().get_value().is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn web_identity_and_client_grants_send_the_token_in_the_query() {
    let fake = Fake::start(|r| match r.q("Action") {
        Some("AssumeRoleWithWebIdentity") => Resp::xml(200, &sts_body("AssumeRoleWithWebIdentity")),
        _ => Resp::xml(200, &sts_body("AssumeRoleWithClientGrants")),
    })
    .await;
    let endpoint = format!("http://{}", fake.host());
    let c = new_sts_web_identity(&endpoint, Box::new(|| Ok(WebIdentityToken { token: "jwt".into(), access_token: String::new(), expiry: 1200 }))).unwrap();
    assert_eq!(c.get_value().unwrap().access_key_id, "STSAK");
    let r = fake.last();
    assert_eq!(r.method, "POST");
    assert_eq!((r.q("WebIdentityToken"), r.q("DurationSeconds"), r.q("Version")), (Some("jwt"), Some("1200"), Some("2011-06-15")));
    assert!(!r.has_query("RoleArn"));
    let c = new_sts_client_grants(&endpoint, Box::new(|| Ok(ClientGrantsToken { token: "tok".into(), expiry: 0 }))).unwrap();
    assert_eq!(c.get_value().unwrap().session_token, "STSTOK");
    let r = fake.last();
    assert_eq!((r.q("Action"), r.q("Token")), (Some("AssumeRoleWithClientGrants"), Some("tok")));
    assert!(!r.has_query("DurationSeconds"));
    // token function errors surface
    let c = new_sts_web_identity(&endpoint, Box::new(|| Err(anyhow::anyhow!("no token")))).unwrap();
    assert_eq!(c.get_value().unwrap_err().to_string(), "no token");
    let c = new_sts_client_grants(&endpoint, Box::new(|| Err(anyhow::anyhow!("no grant")))).unwrap();
    assert_eq!(c.get_value().unwrap_err().to_string(), "no grant");
    assert_eq!(new_sts_web_identity("", Box::new(|| unreachable!())).unwrap_err().to_string(), "STS endpoint cannot be empty");
    assert_eq!(new_sts_client_grants("", Box::new(|| unreachable!())).unwrap_err().to_string(), "STS endpoint cannot be empty");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn web_identity_with_role_arn_adds_role_and_session_name() {
    let fake = Fake::start(|_| Resp::xml(200, &sts_body("AssumeRoleWithWebIdentity"))).await;
    let endpoint = format!("http://{}?x=1", fake.host());
    let p = STSWebIdentity {
        sts_endpoint: endpoint.clone(),
        get_web_id_token_expiry: Some(Box::new(|| Ok(WebIdentityToken { token: "jwt".into(), ..Default::default() }))),
        role_arn: "arn:role".into(),
        role_session_name: "named".into(),
        policy: "{}".into(),
        ..Default::default()
    };
    let c = new(Box::new(p));
    c.get_value().unwrap();
    let r = fake.last();
    assert_eq!((r.q("RoleArn"), r.q("RoleSessionName"), r.q("Policy"), r.q("x")), (Some("arn:role"), Some("named"), Some("{}"), Some("1")));
    // generated session name when none is configured
    let p = STSWebIdentity { sts_endpoint: endpoint, get_web_id_token_expiry: Some(Box::new(|| Ok(WebIdentityToken::default()))), role_arn: "arn:role".into(), ..Default::default() };
    new(Box::new(p)).get_value().unwrap();
    assert!(!fake.last().q("RoleSessionName").unwrap().is_empty());
    // no token function at all
    let e = STSWebIdentity::default().retrieve().unwrap_err();
    assert_eq!(e.to_string(), "STSWebIdentity: no web identity token function");
    let e = STSClientGrants::default().retrieve().unwrap_err();
    assert_eq!(e.to_string(), "STSClientGrants: no token function");
    assert!(format!("{:?}", STSWebIdentity::default()).contains("STSWebIdentity"));
    assert!(format!("{:?}", STSClientGrants::default()).contains("STSClientGrants"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ldap_identity_keeps_the_password_out_of_the_url() {
    let fake = Fake::start(|_| Resp::xml(200, &sts_body("AssumeRoleWithLDAPIdentity"))).await;
    let endpoint = format!("http://{}", fake.host());
    let c = new_ldap_identity(&endpoint, "alice", "p@ss word").unwrap();
    assert_eq!(c.get_value().unwrap().access_key_id, "STSAK");
    let r = fake.last();
    assert!(r.query.is_empty(), "{:?}", r.query);
    assert_eq!(r.header("content-type"), Some("application/x-www-form-urlencoded"));
    let body = r.body_str();
    assert!(body.contains("LDAPUsername=alice") && body.contains("LDAPPassword=p%40ss+word"), "{}", body);
    let p = LDAPIdentity { sts_endpoint: endpoint, ldap_username: "bob".into(), ldap_password: "x".into(), policy: "{}".into(), requested_expiry: 600, ..Default::default() };
    new(Box::new(p)).get_value().unwrap();
    let body = fake.last().body_str();
    assert!(body.contains("Policy=%7B%7D") && body.contains("DurationSeconds=600"), "{}", body);
    assert_eq!(new_ldap_identity("", "u", "p").unwrap_err().to_string(), "STS endpoint cannot be empty");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn iam_reads_the_ec2_metadata_service() {
    let _g = env_guard();
    clear_env();
    let fake = Fake::start(|r| match (r.method.as_str(), r.path.as_str()) {
        ("PUT", "/latest/api/token") => Resp::ok().body(b"imds-token"),
        ("GET", "/latest/meta-data/iam/security-credentials/") => Resp::ok().body(b"my-role\n"),
        ("GET", "/latest/meta-data/iam/security-credentials/my-role") => Resp::ok().body(json_body().as_bytes()),
        _ => Resp::new(404),
    })
    .await;
    let c = new_iam(&format!("http://{}/", fake.host()));
    let v = c.get_value().unwrap();
    assert_eq!((v.access_key_id.as_str(), v.secret_access_key.as_str(), v.session_token.as_str()), ("IAMAK", "IAMSK", "IAMTOK"));
    assert!(fake.requests().iter().skip(1).all(|r| r.header("x-aws-ec2-metadata-token") == Some("imds-token")));
    assert!(!c.is_expired());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn iam_falls_back_to_imdsv1_and_reports_failures() {
    let _g = env_guard();
    clear_env();
    // no token endpoint: requests go out without the token header
    let v1 = Fake::start(|r| match r.path.as_str() {
        "/latest/meta-data/iam/security-credentials/" => Resp::ok().body(b"r1"),
        "/latest/meta-data/iam/security-credentials/r1" => Resp::ok().body(json_body().as_bytes()),
        _ => Resp::new(404),
    })
    .await;
    assert_eq!(new_iam(&format!("http://{}", v1.host())).get_value().unwrap().access_key_id, "IAMAK");
    assert!(v1.requests().iter().all(|r| r.header("x-aws-ec2-metadata-token").is_none()));
    // listing fails
    let broken = Fake::start(|_| Resp::new(500).body(b"down")).await;
    assert!(new_iam(&format!("http://{}", broken.host())).get_value().is_err());
    // no role attached
    let norole = Fake::start(|r| if r.path.ends_with("security-credentials/") { Resp::ok() } else { Resp::new(404) }).await;
    assert_eq!(new_iam(&format!("http://{}", norole.host())).get_value().unwrap_err().to_string(), "No IAM roles attached to this EC2 service");
    // role document fails
    let nodoc = Fake::start(|r| if r.path.ends_with("security-credentials/") { Resp::ok().body(b"r") } else { Resp::new(403) }).await;
    assert!(new_iam(&format!("http://{}", nodoc.host())).get_value().is_err());
    // role document reports an error code or is not json
    let failure = Fake::start(|r| if r.path.ends_with("security-credentials/") { Resp::ok().body(b"r") } else { Resp::ok().body(br#"{"Code":"Failed","Message":"bad role"}"#) }).await;
    assert_eq!(new_iam(&format!("http://{}", failure.host())).get_value().unwrap_err().to_string(), "Failed: bad role");
    let junk = Fake::start(|r| if r.path.ends_with("security-credentials/") { Resp::ok().body(b"r") } else { Resp::ok().body(b"not json") }).await;
    assert!(new_iam(&format!("http://{}", junk.host())).get_value().is_err());
    // the document may omit Expiration (one hour is assumed) and use SessionToken
    let loose = Fake::start(|r| if r.path.ends_with("security-credentials/") { Resp::ok().body(b"r") } else { Resp::ok().body(br#"{"AccessKeyId":"A","SecretAccessKey":"S","SessionToken":"ST"}"#) }).await;
    let v = new_iam(&format!("http://{}", loose.host())).get_value().unwrap();
    assert_eq!((v.access_key_id.as_str(), v.session_token.as_str()), ("A", "ST"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn iam_container_credentials_use_the_configured_uri_and_token() {
    let _g = env_guard();
    clear_env();
    let fake = Fake::start(|r| match r.header("authorization") {
        Some("secret-token") => Resp::ok().body(json_body().as_bytes()),
        Some(_) => Resp::new(403),
        None => Resp::new(401),
    })
    .await;
    let uri = format!("http://{}/creds", fake.host());
    let p = IAM::<()> { container: Container { credentials_full_uri: uri.clone(), authorization_token: "secret-token".into(), ..Default::default() }, ..Default::default() };
    assert_eq!(new(Box::new(p)).get_value().unwrap().access_key_id, "IAMAK");
    assert_eq!(fake.last().path, "/creds");
    // token from a file
    let directory = std::env::temp_dir().join(format!("s3client-iam-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let token = directory.join("token");
    std::fs::write(&token, "secret-token\n").unwrap();
    let p = IAM::<()> { container: Container { credentials_full_uri: uri.clone(), authorization_token_file: token.to_string_lossy().to_string(), ..Default::default() }, ..Default::default() };
    assert_eq!(new(Box::new(p)).get_value().unwrap().access_key_id, "IAMAK");
    let p = IAM::<()> { container: Container { credentials_full_uri: uri.clone(), authorization_token_file: directory.join("missing").to_string_lossy().to_string(), ..Default::default() }, ..Default::default() };
    assert!(new(Box::new(p)).get_value().is_err());
    // wrong token: the endpoint refuses
    let p = IAM::<()> { container: Container { credentials_full_uri: uri.clone(), authorization_token: "wrong".into(), ..Default::default() }, ..Default::default() };
    assert_eq!(s3lite_errkit::find::<_, ErrorResponse>(&new(Box::new(p)).get_value().unwrap_err()).unwrap().status_code, 403);
    // everything from the environment
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("AWS_CONTAINER_CREDENTIALS_FULL_URI", &uri) };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("AWS_CONTAINER_AUTHORIZATION_TOKEN", "secret-token") };
    assert_eq!(new_iam("").get_value().unwrap().access_key_id, "IAMAK");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::remove_var("AWS_CONTAINER_AUTHORIZATION_TOKEN") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("AWS_CONTAINER_AUTHORIZATION_TOKEN_FILE", &token) };
    assert_eq!(new_iam("").get_value().unwrap().access_key_id, "IAMAK");
    // relative uri addresses the fixed link-local address: only the failure is observable
    clear_env();
    let p = IAM::<()> { container: Container { credentials_relative_uri: "/v2/credentials/x".into(), ..Default::default() }, ..Default::default() };
    let _ = new(Box::new(p)).get_value();
    clear_env();
    let _ = std::fs::remove_dir_all(&directory);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn iam_web_identity_file_errors_are_reported() {
    let _g = env_guard();
    clear_env();
    let directory = std::env::temp_dir().join(format!("s3client-eks-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let missing = IAM::<()> { eks_identity: EKSIdentity { token_file: directory.join("nope").to_string_lossy().to_string(), role_arn: "arn:role".into(), role_session_name: "s".into() }, ..Default::default() };
    assert!(new(Box::new(missing)).get_value().is_err());
    // with a token file the request goes to the regional STS endpoint, which is not reachable from tests;
    // the three regional spellings only differ in the host name
    let token = directory.join("token");
    std::fs::write(&token, "web-token").unwrap();
    for region in ["cn-test-1", "xx-test-1", ""] {
        let p = IAM::<()> {
            region: region.into(),
            eks_identity: EKSIdentity { token_file: token.to_string_lossy().to_string(), role_arn: "arn:role".into(), role_session_name: String::new() },
            ..Default::default()
        };
        assert!(new(Box::new(p)).get_value().is_err(), "region {region:?}");
    }
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("AWS_REGION", "invalid.test") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("AWS_WEB_IDENTITY_TOKEN_FILE", &token) };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("AWS_ROLE_ARN", "arn:role") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("AWS_ROLE_SESSION_NAME", "s") };
    assert!(new_iam("").get_value().is_err());
    clear_env();
    let _ = std::fs::remove_dir_all(&directory);
}
