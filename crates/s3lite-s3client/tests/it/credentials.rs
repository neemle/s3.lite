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
        "<{0}Response><{0}Result><Credentials><AccessKeyId>STSAK</AccessKeyId><SecretAccessKey>STSSK</SecretAccessKey><SessionToken>STSTOK</SessionToken><Expiration>2099-01-01T00:00:00Z</Expiration></Credentials></{0}Result></{0}Response>",
        root
    )
}

fn json_body() -> String {
    r#"{"Code":"Success","AccessKeyId":"IAMAK","SecretAccessKey":"IAMSK","Token":"IAMTOK","Expiration":"2099-01-01T00:00:00Z"}"#.to_string()
}

#[test]
fn signature_types_classify_themselves() {
    assert!(SignatureV2.IsV2() && !SignatureV4.IsV2());
    assert!(SignatureV4.IsV4() && SignatureDefault.IsV4() && !SignatureV2.IsV4());
    assert!(SignatureV4Streaming.IsStreamingV4() && !SignatureV4.IsStreamingV4());
    assert!(SignatureAnonymous.IsAnonymous() && !SignatureV4.IsAnonymous());
}

#[test]
fn static_credentials_are_cached_and_anonymous_without_keys() {
    let c = NewStaticV4("AK", "SK", "TOK");
    let v = c.Get().unwrap();
    assert_eq!((v.AccessKeyID.as_str(), v.SecretAccessKey.as_str(), v.SessionToken.as_str()), ("AK", "SK", "TOK"));
    assert_eq!(v.SignerType, SignatureV4);
    assert!(!c.IsExpired() || c.Get().is_ok());
    c.Expire();
    assert!(c.IsExpired());
    assert_eq!(c.Get().unwrap(), v);
    assert!(!c.IsExpired());
    assert_eq!(c.GetWithContext(&()).unwrap(), v);
    assert_eq!(NewStaticV2("AK", "SK", "").Get().unwrap().SignerType, SignatureV2);
    let anon = NewStaticV4("", "", "").Get().unwrap();
    assert_eq!(anon.SignerType, SignatureAnonymous);
    assert_eq!(anon.AccessKeyID, "");
    assert_eq!(NewStatic("AK", "SK", "", SignatureV4Streaming).Get().unwrap().SignerType, SignatureV4Streaming);
    // the default Credentials has no provider
    let none = Credentials::default();
    assert_eq!(none.Get().unwrap(), Value::default());
    none.Expire();
    assert!(!none.IsExpired());
    assert_eq!(format!("{:?}", c), "Credentials{..}");
}

struct Counting {
    calls: Arc<AtomicI32>,
    expired: Arc<AtomicI32>,
    fail_from: i32,
}

impl Provider for Counting {
    fn Retrieve(&self) -> anyhow::Result<Value> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        if self.fail_from > 0 && n >= self.fail_from {
            return Err(anyhow::anyhow!("retrieve failed on call {}", n));
        }
        Ok(Value { AccessKeyID: format!("AK{}", n), SecretAccessKey: "SK".into(), ..Default::default() })
    }

    fn IsExpired(&self) -> bool {
        self.expired.load(Ordering::SeqCst) > 0
    }
}

#[test]
fn provider_is_retrieved_again_only_after_expiry_and_errors_surface() {
    let (calls, expired) = (Arc::new(AtomicI32::new(0)), Arc::new(AtomicI32::new(0)));
    let c = New(Box::new(Counting { calls: calls.clone(), expired: expired.clone(), fail_from: 3 }));
    assert!(c.IsExpired(), "never retrieved");
    assert_eq!(c.Get().unwrap().AccessKeyID, "AK1");
    assert_eq!(c.Get().unwrap().AccessKeyID, "AK1");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    expired.store(1, Ordering::SeqCst);
    assert!(c.IsExpired());
    assert_eq!(c.Get().unwrap().AccessKeyID, "AK2");
    let err = c.Get().unwrap_err();
    assert_eq!(err.to_string(), "retrieve failed on call 3");
}

#[test]
fn chain_picks_the_first_provider_with_a_key() {
    let empty = NewChainCredentials(vec![Box::new(Static::default())]);
    assert_eq!(empty.Get().unwrap().SignerType, SignatureAnonymous);
    let failing = Counting { calls: Arc::new(AtomicI32::new(0)), expired: Arc::new(AtomicI32::new(0)), fail_from: 1 };
    let c = NewChainCredentials(vec![Box::new(failing), Box::new(Static::default()), Box::new(Static { Value: NewStaticV4("AK", "SK", "").Get().unwrap() })]);
    assert_eq!(c.Get().unwrap().AccessKeyID, "AK");
    assert!(!Chain { Providers: vec![] }.IsExpired());
}

#[test]
fn environment_providers_read_aws_and_server_variables() {
    let _g = env_guard();
    clear_env();
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("AWS_ACCESS_KEY_ID", "A1") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("AWS_SECRET_ACCESS_KEY", "S1") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("AWS_SESSION_TOKEN", "T1") };
    let v = NewEnvAWS().Get().unwrap();
    assert_eq!((v.AccessKeyID.as_str(), v.SecretAccessKey.as_str(), v.SessionToken.as_str()), ("A1", "S1", "T1"));
    assert!(!EnvAWS.IsExpired());
    clear_env();
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("AWS_ACCESS_KEY", "A2") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("AWS_SECRET_KEY", "S2") };
    let v = NewEnvAWS().Get().unwrap();
    assert_eq!((v.AccessKeyID.as_str(), v.SecretAccessKey.as_str(), v.SessionToken.as_str()), ("A2", "S2", ""));
    clear_env();
    assert_eq!(NewEnvAWS().Get().unwrap().AccessKeyID, "");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_ROOT_USER", "RU") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_ROOT_PASSWORD", "RP") };
    let v = NewEnvSrv().Get().unwrap();
    assert_eq!((v.AccessKeyID.as_str(), v.SecretAccessKey.as_str()), ("RU", "RP"));
    clear_env();
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_ACCESS_KEY", "LA") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_SECRET_KEY", "LS") };
    let v = NewEnvSrv().Get().unwrap();
    assert_eq!((v.AccessKeyID.as_str(), v.SecretAccessKey.as_str()), ("LA", "LS"));
    assert!(!EnvServer.IsExpired());
    // a chain over both prefers the first provider that has a key
    clear_env();
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_ROOT_USER", "RU") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_ROOT_PASSWORD", "RP") };
    let chain = NewChainCredentials(vec![Box::new(EnvAWS), Box::new(EnvServer)]);
    assert_eq!(chain.Get().unwrap().AccessKeyID, "RU");
    clear_env();
}

#[test]
fn expiry_window_scales_the_remaining_lifetime() {
    let e = Expiry::default();
    assert!(e.IsExpired(), "unset expiry is expired");
    let now = Timestamp::now();
    e.SetExpiration(now + chrono::Duration::hours(10), 0.8);
    assert!(!e.IsExpired());
    let copy = e.clone();
    assert!(!copy.IsExpired());
    e.SetExpiration(now - chrono::Duration::hours(1), 0.8);
    assert!(e.IsExpired());
    assert!(!copy.IsExpired(), "clone is independent");
    let _ = format!("{:?}", copy);
}

fn assume_role_opts() -> STSAssumeRoleOptions {
    STSAssumeRoleOptions {
        AccessKey: "AK".into(),
        SecretKey: "SK".into(),
        Location: "eu-west-1".into(),
        DurationSeconds: 900,
        Policy: "{}".into(),
        RoleARN: "arn:role".into(),
        RoleSessionName: "sess".into(),
        ExternalID: "ext".into(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn assume_role_posts_a_signed_form_and_parses_credentials() {
    let fake = Fake::start(|_| Resp::xml(200, &sts_body("AssumeRole"))).await;
    let endpoint = format!("http://{}", fake.host());
    let c = NewSTSAssumeRole(&endpoint, assume_role_opts()).unwrap();
    let v = c.Get().unwrap();
    assert_eq!((v.AccessKeyID.as_str(), v.SecretAccessKey.as_str(), v.SessionToken.as_str()), ("STSAK", "STSSK", "STSTOK"));
    assert!(!c.IsExpired());
    let r = fake.last();
    assert_eq!(r.method, "POST");
    let auth = r.header("authorization").unwrap();
    assert!(auth.starts_with("AWS4-HMAC-SHA256 Credential=AK/") && auth.contains("/eu-west-1/sts/aws4_request"), "{}", auth);
    let body = r.body_str();
    for part in ["Action=AssumeRole", "Version=2011-06-15", "DurationSeconds=900", "Policy=%7B%7D", "RoleArn=arn%3Arole", "RoleSessionName=sess", "ExternalId=ext"] {
        assert!(body.contains(part), "{} in {}", part, body);
    }
    // defaults: no optional fields, default duration and region
    let c = NewSTSAssumeRole(&endpoint, STSAssumeRoleOptions { AccessKey: "AK".into(), SecretKey: "SK".into(), ..Default::default() }).unwrap();
    c.Get().unwrap();
    assert!(fake.last().body_str().contains("DurationSeconds=3600"));
    assert!(fake.last().header("authorization").unwrap().contains("/us-east-1/sts/"));
    assert!(!fake.last().body_str().contains("Policy"));
}

#[test]
fn assume_role_validates_its_arguments() {
    assert_eq!(NewSTSAssumeRole("", assume_role_opts()).unwrap_err().to_string(), "STS endpoint cannot be empty");
    let no_keys = NewSTSAssumeRole("http://x", STSAssumeRoleOptions::default()).unwrap_err();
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
    let c = NewSTSAssumeRole(&format!("{}/?n=xml", base), assume_role_opts()).unwrap();
    let e = c.Get().unwrap_err();
    let er = s3lite_errkit::find::<_, ErrorResponse>(&e).expect("ErrorResponse");
    assert_eq!((er.Code.as_str(), er.Message.as_str(), er.RequestID.as_str(), er.StatusCode), ("AccessDenied", "nope", "R9", 403));
    assert_eq!(er.to_string(), "nope");
    let c = NewSTSAssumeRole(&format!("{}/?n=bare", base), assume_role_opts()).unwrap();
    assert_eq!(s3lite_errkit::find::<_, ErrorResponse>(&c.Get().unwrap_err()).unwrap().Code, "Bare");
    let c = NewSTSAssumeRole(&format!("{}/?n=other", base), assume_role_opts()).unwrap();
    let e = c.Get().unwrap_err();
    let er = s3lite_errkit::find::<_, ErrorResponse>(&e).unwrap();
    assert_eq!((er.Code.as_str(), er.Message.as_str()), ("500", "plain failure"));
    // a 200 without a Credentials element is an error too
    let empty = Fake::start(|_| Resp::xml(200, "<AssumeRoleResponse/>")).await;
    let c = NewSTSAssumeRole(&format!("http://{}", empty.host()), assume_role_opts()).unwrap();
    assert_eq!(c.Get().unwrap_err().to_string(), "STS response without Credentials");
    let garbage = Fake::start(|_| Resp::new(200).body(b"<<<")).await;
    let c = NewSTSAssumeRole(&format!("http://{}", garbage.host()), assume_role_opts()).unwrap();
    assert!(c.Get().is_err());
    // unreachable endpoint
    let gone = Fake::start(|_| Resp::ok()).await;
    let url = format!("http://{}", gone.host());
    drop(gone);
    assert!(NewSTSAssumeRole(&url, assume_role_opts()).unwrap().Get().is_err());
    assert!(NewSTSAssumeRole("not a url", assume_role_opts()).unwrap().Get().is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn web_identity_and_client_grants_send_the_token_in_the_query() {
    let fake = Fake::start(|r| match r.q("Action") {
        Some("AssumeRoleWithWebIdentity") => Resp::xml(200, &sts_body("AssumeRoleWithWebIdentity")),
        _ => Resp::xml(200, &sts_body("AssumeRoleWithClientGrants")),
    })
    .await;
    let endpoint = format!("http://{}", fake.host());
    let c = NewSTSWebIdentity(&endpoint, Box::new(|| Ok(WebIdentityToken { Token: "jwt".into(), AccessToken: String::new(), Expiry: 1200 }))).unwrap();
    assert_eq!(c.Get().unwrap().AccessKeyID, "STSAK");
    let r = fake.last();
    assert_eq!(r.method, "POST");
    assert_eq!((r.q("WebIdentityToken"), r.q("DurationSeconds"), r.q("Version")), (Some("jwt"), Some("1200"), Some("2011-06-15")));
    assert!(!r.has_query("RoleArn"));
    let c = NewSTSClientGrants(&endpoint, Box::new(|| Ok(ClientGrantsToken { Token: "tok".into(), Expiry: 0 }))).unwrap();
    assert_eq!(c.Get().unwrap().SessionToken, "STSTOK");
    let r = fake.last();
    assert_eq!((r.q("Action"), r.q("Token")), (Some("AssumeRoleWithClientGrants"), Some("tok")));
    assert!(!r.has_query("DurationSeconds"));
    // token function errors surface
    let c = NewSTSWebIdentity(&endpoint, Box::new(|| Err(anyhow::anyhow!("no token")))).unwrap();
    assert_eq!(c.Get().unwrap_err().to_string(), "no token");
    let c = NewSTSClientGrants(&endpoint, Box::new(|| Err(anyhow::anyhow!("no grant")))).unwrap();
    assert_eq!(c.Get().unwrap_err().to_string(), "no grant");
    assert_eq!(NewSTSWebIdentity("", Box::new(|| unreachable!())).unwrap_err().to_string(), "STS endpoint cannot be empty");
    assert_eq!(NewSTSClientGrants("", Box::new(|| unreachable!())).unwrap_err().to_string(), "STS endpoint cannot be empty");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn web_identity_with_role_arn_adds_role_and_session_name() {
    let fake = Fake::start(|_| Resp::xml(200, &sts_body("AssumeRoleWithWebIdentity"))).await;
    let endpoint = format!("http://{}?x=1", fake.host());
    let p = STSWebIdentity {
        STSEndpoint: endpoint.clone(),
        GetWebIDTokenExpiry: Some(Box::new(|| Ok(WebIdentityToken { Token: "jwt".into(), ..Default::default() }))),
        RoleARN: "arn:role".into(),
        roleSessionName: "named".into(),
        Policy: "{}".into(),
        ..Default::default()
    };
    let c = New(Box::new(p));
    c.Get().unwrap();
    let r = fake.last();
    assert_eq!((r.q("RoleArn"), r.q("RoleSessionName"), r.q("Policy"), r.q("x")), (Some("arn:role"), Some("named"), Some("{}"), Some("1")));
    // generated session name when none is configured
    let p = STSWebIdentity { STSEndpoint: endpoint, GetWebIDTokenExpiry: Some(Box::new(|| Ok(WebIdentityToken::default()))), RoleARN: "arn:role".into(), ..Default::default() };
    New(Box::new(p)).Get().unwrap();
    assert!(!fake.last().q("RoleSessionName").unwrap().is_empty());
    // no token function at all
    let e = STSWebIdentity::default().Retrieve().unwrap_err();
    assert_eq!(e.to_string(), "STSWebIdentity: no web identity token function");
    let e = STSClientGrants::default().Retrieve().unwrap_err();
    assert_eq!(e.to_string(), "STSClientGrants: no token function");
    assert!(format!("{:?}", STSWebIdentity::default()).contains("STSWebIdentity"));
    assert!(format!("{:?}", STSClientGrants::default()).contains("STSClientGrants"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ldap_identity_keeps_the_password_out_of_the_url() {
    let fake = Fake::start(|_| Resp::xml(200, &sts_body("AssumeRoleWithLDAPIdentity"))).await;
    let endpoint = format!("http://{}", fake.host());
    let c = NewLDAPIdentity(&endpoint, "alice", "p@ss word").unwrap();
    assert_eq!(c.Get().unwrap().AccessKeyID, "STSAK");
    let r = fake.last();
    assert!(r.query.is_empty(), "{:?}", r.query);
    assert_eq!(r.header("content-type"), Some("application/x-www-form-urlencoded"));
    let body = r.body_str();
    assert!(body.contains("LDAPUsername=alice") && body.contains("LDAPPassword=p%40ss+word"), "{}", body);
    let p = LDAPIdentity { STSEndpoint: endpoint, LDAPUsername: "bob".into(), LDAPPassword: "x".into(), Policy: "{}".into(), RequestedExpiry: 600, ..Default::default() };
    New(Box::new(p)).Get().unwrap();
    let body = fake.last().body_str();
    assert!(body.contains("Policy=%7B%7D") && body.contains("DurationSeconds=600"), "{}", body);
    assert_eq!(NewLDAPIdentity("", "u", "p").unwrap_err().to_string(), "STS endpoint cannot be empty");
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
    let c = NewIAM(&format!("http://{}/", fake.host()));
    let v = c.Get().unwrap();
    assert_eq!((v.AccessKeyID.as_str(), v.SecretAccessKey.as_str(), v.SessionToken.as_str()), ("IAMAK", "IAMSK", "IAMTOK"));
    assert!(fake.requests().iter().skip(1).all(|r| r.header("x-aws-ec2-metadata-token") == Some("imds-token")));
    assert!(!c.IsExpired());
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
    assert_eq!(NewIAM(&format!("http://{}", v1.host())).Get().unwrap().AccessKeyID, "IAMAK");
    assert!(v1.requests().iter().all(|r| r.header("x-aws-ec2-metadata-token").is_none()));
    // listing fails
    let broken = Fake::start(|_| Resp::new(500).body(b"down")).await;
    assert!(NewIAM(&format!("http://{}", broken.host())).Get().is_err());
    // no role attached
    let norole = Fake::start(|r| if r.path.ends_with("security-credentials/") { Resp::ok() } else { Resp::new(404) }).await;
    assert_eq!(NewIAM(&format!("http://{}", norole.host())).Get().unwrap_err().to_string(), "No IAM roles attached to this EC2 service");
    // role document fails
    let nodoc = Fake::start(|r| if r.path.ends_with("security-credentials/") { Resp::ok().body(b"r") } else { Resp::new(403) }).await;
    assert!(NewIAM(&format!("http://{}", nodoc.host())).Get().is_err());
    // role document reports an error code or is not json
    let failure = Fake::start(|r| if r.path.ends_with("security-credentials/") { Resp::ok().body(b"r") } else { Resp::ok().body(br#"{"Code":"Failed","Message":"bad role"}"#) }).await;
    assert_eq!(NewIAM(&format!("http://{}", failure.host())).Get().unwrap_err().to_string(), "Failed: bad role");
    let junk = Fake::start(|r| if r.path.ends_with("security-credentials/") { Resp::ok().body(b"r") } else { Resp::ok().body(b"not json") }).await;
    assert!(NewIAM(&format!("http://{}", junk.host())).Get().is_err());
    // the document may omit Expiration (one hour is assumed) and use SessionToken
    let loose = Fake::start(|r| if r.path.ends_with("security-credentials/") { Resp::ok().body(b"r") } else { Resp::ok().body(br#"{"AccessKeyId":"A","SecretAccessKey":"S","SessionToken":"ST"}"#) }).await;
    let v = NewIAM(&format!("http://{}", loose.host())).Get().unwrap();
    assert_eq!((v.AccessKeyID.as_str(), v.SessionToken.as_str()), ("A", "ST"));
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
    let p = IAM::<()> { Container: Container { CredentialsFullURI: uri.clone(), AuthorizationToken: "secret-token".into(), ..Default::default() }, ..Default::default() };
    assert_eq!(New(Box::new(p)).Get().unwrap().AccessKeyID, "IAMAK");
    assert_eq!(fake.last().path, "/creds");
    // token from a file
    let dir = std::env::temp_dir().join(format!("s3client-iam-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let tok = dir.join("token");
    std::fs::write(&tok, "secret-token\n").unwrap();
    let p = IAM::<()> { Container: Container { CredentialsFullURI: uri.clone(), AuthorizationTokenFile: tok.to_string_lossy().to_string(), ..Default::default() }, ..Default::default() };
    assert_eq!(New(Box::new(p)).Get().unwrap().AccessKeyID, "IAMAK");
    let p = IAM::<()> { Container: Container { CredentialsFullURI: uri.clone(), AuthorizationTokenFile: dir.join("missing").to_string_lossy().to_string(), ..Default::default() }, ..Default::default() };
    assert!(New(Box::new(p)).Get().is_err());
    // wrong token: the endpoint refuses
    let p = IAM::<()> { Container: Container { CredentialsFullURI: uri.clone(), AuthorizationToken: "wrong".into(), ..Default::default() }, ..Default::default() };
    assert_eq!(s3lite_errkit::find::<_, ErrorResponse>(&New(Box::new(p)).Get().unwrap_err()).unwrap().StatusCode, 403);
    // everything from the environment
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("AWS_CONTAINER_CREDENTIALS_FULL_URI", &uri) };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("AWS_CONTAINER_AUTHORIZATION_TOKEN", "secret-token") };
    assert_eq!(NewIAM("").Get().unwrap().AccessKeyID, "IAMAK");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::remove_var("AWS_CONTAINER_AUTHORIZATION_TOKEN") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("AWS_CONTAINER_AUTHORIZATION_TOKEN_FILE", &tok) };
    assert_eq!(NewIAM("").Get().unwrap().AccessKeyID, "IAMAK");
    // relative uri addresses the fixed link-local address: only the failure is observable
    clear_env();
    let p = IAM::<()> { Container: Container { CredentialsRelativeURI: "/v2/credentials/x".into(), ..Default::default() }, ..Default::default() };
    let _ = New(Box::new(p)).Get();
    clear_env();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn iam_web_identity_file_errors_are_reported() {
    let _g = env_guard();
    clear_env();
    let dir = std::env::temp_dir().join(format!("s3client-eks-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let missing = IAM::<()> { EKSIdentity: EKSIdentity { TokenFile: dir.join("nope").to_string_lossy().to_string(), RoleARN: "arn:role".into(), RoleSessionName: "s".into() }, ..Default::default() };
    assert!(New(Box::new(missing)).Get().is_err());
    // with a token file the request goes to the regional STS endpoint, which is not reachable from tests;
    // the three regional spellings only differ in the host name
    let tok = dir.join("token");
    std::fs::write(&tok, "web-token").unwrap();
    for region in ["cn-test-1", "xx-test-1", ""] {
        let p = IAM::<()> {
            Region: region.into(),
            EKSIdentity: EKSIdentity { TokenFile: tok.to_string_lossy().to_string(), RoleARN: "arn:role".into(), RoleSessionName: String::new() },
            ..Default::default()
        };
        assert!(New(Box::new(p)).Get().is_err(), "region {:?}", region);
    }
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("AWS_REGION", "invalid.test") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("AWS_WEB_IDENTITY_TOKEN_FILE", &tok) };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("AWS_ROLE_ARN", "arn:role") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("AWS_ROLE_SESSION_NAME", "s") };
    assert!(NewIAM("").Get().is_err());
    clear_env();
    let _ = std::fs::remove_dir_all(&dir);
}
