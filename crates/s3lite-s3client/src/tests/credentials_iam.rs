//! The IAM credentials provider (instance metadata, container credentials, web identity at STS) against scripted endpoints.
//! The environment of the process is never touched: the provider is handed an `IamEnvironment`.
use super::fake::{Fake, Resp};
use anyhow::anyhow;
use crate::pkg::credentials::{EKSIdentity, Expiry, IAM, IamEnvironment, Provider, Value, credentials, new};
use base64::Engine as _;
use crate::ErrorResponse;
use s3lite_time::Timestamp;

fn role_document() -> &'static str {
    r#"{"Code":"Success","AccessKeyId":"IAMAK","SecretAccessKey":"IAMSK","Token":"IAMTOK","Expiration":"2099-01-01T00:00:00Z"}"#
}

fn sts_document() -> String {
    "<AssumeRoleWithWebIdentityResponse><AssumeRoleWithWebIdentityResult><Credentials><AccessKeyId>STSAK</AccessKeyId><SecretAccessKey>STSSK</SecretAccessKey><SessionToken>STSTOK</SessionToken><Expiration>2099-01-01T00:00:00Z</Expiration></Credentials></AssumeRoleWithWebIdentityResult></AssumeRoleWithWebIdentityResponse>".to_string()
}

fn iam_at(fake: &Fake) -> IAM {
    IAM { endpoint: format!("http://{}/", fake.host()), ..Default::default() }
}

fn code_of(error: &anyhow::Error) -> String {
    crate::to_error_response(error).code
}

/// An instance metadata service: IMDSv2 token, role list, role document.
fn metadata_service(token: Resp, roles: &'static str, role: Resp) -> impl Fn(&super::fake::Req) -> Resp + Send + Sync + 'static {
    move |request| match (request.method.as_str(), request.path.as_str()) {
        ("PUT", "/latest/api/token") => token.clone(),
        ("GET", "/latest/meta-data/iam/security-credentials/") => Resp::ok().body(roles.as_bytes()),
        ("GET", "/latest/meta-data/iam/security-credentials/role-a") => role.clone(),
        _ => Resp::new(404),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn instance_metadata_credentials_use_the_v2_token_and_expire_with_their_lifetime() {
    let fake = Fake::start(metadata_service(Resp::ok().body(b"TOKEN\n"), "role-a\nrole-b\n", Resp::ok().body(role_document().as_bytes()))).await;
    let iam = iam_at(&fake);
    assert!(iam.is_expired(), "nothing retrieved yet");
    let value = iam.retrieve_in(&IamEnvironment::default()).unwrap();
    assert_eq!((value.access_key_id.as_str(), value.secret_access_key.as_str(), value.session_token.as_str()), ("IAMAK", "IAMSK", "IAMTOK"));
    assert!(!iam.is_expired());
    let requests = fake.requests();
    assert_eq!(requests[0].header("x-aws-ec2-metadata-token-ttl-seconds"), Some("21600"));
    assert_eq!(requests[1].header("x-aws-ec2-metadata-token"), Some("TOKEN"));
    assert_eq!(requests[2].header("x-aws-ec2-metadata-token"), Some("TOKEN"));
    // the credentials can be driven through the cache of Credentials too
    let credentials = new(Box::new(iam_at(&fake)));
    assert_eq!(credentials.get_value().unwrap().access_key_id, "IAMAK");
}

#[tokio::test(flavor = "multi_thread")]
async fn instance_metadata_falls_back_to_v1_without_a_token() {
    for token in [Resp::new(404), Resp::hang_up()] {
        let fake = Fake::start(metadata_service(token, "role-a", Resp::ok().body(br#"{"AccessKeyId":"AK","SecretAccessKey":"SK","SessionToken":"ST","Expiration":"not a time"}"#))).await;
        let iam = iam_at(&fake);
        let value = iam.retrieve_in(&IamEnvironment::default()).unwrap();
        assert_eq!((value.access_key_id.as_str(), value.session_token.as_str()), ("AK", "ST"));
        assert!(fake.requests().iter().skip(1).all(|request| request.header("x-aws-ec2-metadata-token").is_none()));
        assert!(!iam.is_expired(), "an unreadable expiration means one hour");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn instance_metadata_failures_are_errors() {
    let denied = Fake::start(|_| Resp::new(403)).await;
    let error = iam_at(&denied).retrieve_in(&IamEnvironment::default()).unwrap_err();
    assert_eq!(code_of(&error), "403");
    let no_roles = Fake::start(metadata_service(Resp::new(404), "\n", Resp::new(404))).await;
    assert!(iam_at(&no_roles).retrieve_in(&IamEnvironment::default()).unwrap_err().to_string().contains("No IAM roles"));
    let role_missing = Fake::start(metadata_service(Resp::new(404), "role-a", Resp::error(404, "NotFound", "no such role"))).await;
    assert_eq!(code_of(&iam_at(&role_missing).retrieve_in(&IamEnvironment::default()).unwrap_err()), "NotFound");
    let failing = Fake::start(metadata_service(Resp::new(404), "role-a", Resp::ok().body(br#"{"Code":"AssumeRoleUnauthorizedAccess","Message":"not allowed"}"#))).await;
    assert_eq!(iam_at(&failing).retrieve_in(&IamEnvironment::default()).unwrap_err().to_string(), "AssumeRoleUnauthorizedAccess: not allowed");
    let garbage = Fake::start(metadata_service(Resp::new(404), "role-a", Resp::ok().body(b"not json"))).await;
    assert!(iam_at(&garbage).retrieve_in(&IamEnvironment::default()).is_err());
    let down = Fake::start(|_| Resp::hang_up()).await;
    assert!(iam_at(&down).retrieve_in(&IamEnvironment::default()).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn container_credentials_come_from_the_full_uri_with_the_authorization_token() {
    let fake = Fake::start(|request| match request.header("authorization") {
        Some("secret") => Resp::ok().body(role_document().as_bytes()),
        _ => Resp::error(401, "Unauthorized", "token needed"),
    })
    .await;
    let iam = IAM::default();
    let at = |token: &str, token_file: &str| IamEnvironment {
        container_full_uri: Some(format!("http://{}/creds", fake.host())),
        container_token: token.to_string(),
        container_token_file: token_file.to_string(),
        ..Default::default()
    };
    assert_eq!(iam.retrieve_in(&at("secret", "")).unwrap().access_key_id, "IAMAK");
    let file = std::env::temp_dir().join(format!("s3client-container-token-{}", std::process::id()));
    std::fs::write(&file, "secret\n").unwrap();
    assert_eq!(iam.retrieve_in(&at("", file.to_str().unwrap())).unwrap().secret_access_key, "IAMSK");
    std::fs::remove_file(&file).unwrap();
    assert!(iam.retrieve_in(&at("", file.to_str().unwrap())).is_err(), "the token file is gone");
    assert_eq!(code_of(&iam.retrieve_in(&at("", "")).unwrap_err()), "Unauthorized");
    assert_eq!(IAM::default().container_url(&IamEnvironment { container_relative_uri: Some("/v2/credentials/x".into()), ..Default::default() }), "http://169.254.170.2/v2/credentials/x");
    assert_eq!(IAM::default().container_url(&IamEnvironment { container_relative_uri: Some(String::new()), container_full_uri: Some("http://h/p".into()), ..Default::default() }), "http://h/p");
    assert_eq!(IAM::default().container_url(&IamEnvironment::default()), "");
}

#[tokio::test(flavor = "multi_thread")]
async fn web_identity_tokens_are_exchanged_at_sts() {
    let fake = Fake::start(|request| {
        if request.query_value("WebIdentityToken") == Some("jwt") {
            Resp::xml(200, &sts_document())
        } else {
            Resp::xml(400, "<ErrorResponse><Error><Type>Sender</Type><Code>InvalidIdentityToken</Code><Message>bad token</Message></Error><RequestId>REQ</RequestId></ErrorResponse>")
        }
    })
    .await;
    let token_file = std::env::temp_dir().join(format!("s3client-web-identity-{}", std::process::id()));
    std::fs::write(&token_file, "jwt\n").unwrap();
    let identity = |name: &str| EKSIdentity { token_file: token_file.to_str().unwrap().to_string(), role_arn: "arn:aws:iam::1:role/r".into(), role_session_name: name.into() };
    let mut iam = IAM::web_identity(identity("session"));
    iam.endpoint = format!("http://{}", fake.host());
    let value = iam.retrieve_in(&IamEnvironment::default()).unwrap();
    assert_eq!((value.access_key_id.as_str(), value.secret_access_key.as_str(), value.session_token.as_str()), ("STSAK", "STSSK", "STSTOK"));
    let request = fake.last();
    assert_eq!((request.method.as_str(), request.query_value("Action"), request.query_value("RoleArn"), request.query_value("RoleSessionName"), request.query_value("Version")), ("POST", Some("AssumeRoleWithWebIdentity"), Some("arn:aws:iam::1:role/r"), Some("session"), Some("2011-06-15")));
    // without a session name one is made up; the environment fills what the provider leaves empty
    let mut inherited = IAM::web_identity(EKSIdentity::default());
    inherited.endpoint = format!("http://{}", fake.host());
    let environment = IamEnvironment { web_identity_token_file: token_file.to_str().unwrap().to_string(), role_arn: "arn:r".into(), ..Default::default() };
    inherited.retrieve_in(&environment).unwrap();
    assert!(!fake.last().query_value("RoleSessionName").unwrap().is_empty());
    // a rejected token is the error document of STS
    std::fs::write(&token_file, "other").unwrap();
    let error = iam.retrieve_in(&IamEnvironment::default()).unwrap_err();
    let response: ErrorResponse = crate::to_error_response(&error);
    assert_eq!((response.code.as_str(), response.message.as_str(), response.status_code, response.request_id.as_str()), ("InvalidIdentityToken", "bad token", 400, "REQ"));
    std::fs::remove_file(&token_file).unwrap();
    assert!(iam.retrieve_in(&IamEnvironment::default()).is_err(), "the token file is gone");
    // the same provider through the process environment: the missing token file is the error
    let missing = IAM::web_identity(EKSIdentity { token_file: "/nonexistent/s3client-token".into(), role_arn: "arn".into(), ..Default::default() });
    assert!(Provider::retrieve(&missing).is_err());
}

/// The answer of an STS endpoint to a web identity exchange with a readable token file.
fn exchange(status: u16, body: &'static str) -> anyhow::Result<Value> {
    let file = std::env::temp_dir().join(format!("s3client-sts-answers-{}", std::process::id()));
    std::fs::write(&file, "jwt").unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let fake = runtime.block_on(Fake::start(move |_| Resp::new(status).body(body.as_bytes())));
    let mut iam = IAM::web_identity(EKSIdentity { token_file: file.to_str().unwrap().to_string(), role_arn: "arn".into(), role_session_name: "s".into() });
    iam.endpoint = format!("http://{}", fake.host());
    let outcome = iam.retrieve_in(&IamEnvironment::default());
    std::fs::remove_file(&file).unwrap();
    outcome
}

#[test]
fn sts_answers_that_are_not_credentials_are_errors() {
    assert_eq!(code_of(&exchange(500, "internal failure").unwrap_err()), "500");
    assert_eq!(code_of(&exchange(403, "<Error><Code>AccessDenied</Code><Message>m</Message></Error>").unwrap_err()), "AccessDenied");
    assert!(exchange(200, "<Other/>").unwrap_err().to_string().contains("without Credentials"));
    assert!(exchange(200, "<Credentials").is_err());
    // an expiration that does not parse means one hour
    let value = exchange(200, "<Credentials><AccessKeyId>A</AccessKeyId><SecretAccessKey>S</SecretAccessKey><SessionToken>T</SessionToken><Expiration>soon</Expiration></Credentials>").unwrap();
    assert_eq!(value.access_key_id, "A");
}

#[test]
fn the_sts_endpoint_follows_the_region() {
    let iam = IAM::default();
    let sts = |region: &str| iam.sts_endpoint(&IamEnvironment { region: region.into(), ..Default::default() });
    assert_eq!(sts(""), "https://sts.amazonaws.com");
    assert_eq!(sts("eu-west-1"), "https://sts.eu-west-1.amazonaws.com");
    assert_eq!(sts("cn-north-1"), "https://sts.cn-north-1.amazonaws.com.cn");
    let custom = IAM { endpoint: "http://sts.local:9000/".into(), ..Default::default() };
    assert_eq!(custom.sts_endpoint(&IamEnvironment::default()), "http://sts.local:9000");
}

#[test]
fn the_environment_of_the_process_is_read_into_the_provider_environment() {
    // only reads: whatever the variables hold, the result is a complete environment
    let environment = IamEnvironment::from_process();
    assert_eq!(environment.region, std::env::var("AWS_REGION").unwrap_or_default());
    assert_eq!(environment.container_full_uri, std::env::var("AWS_CONTAINER_CREDENTIALS_FULL_URI").ok());
}

#[test]
fn expiry_follows_a_fraction_of_the_remaining_lifetime() {
    let expiry = Expiry::default();
    assert!(expiry.is_expired(), "never set");
    expiry.set_expiration(Timestamp::now() + chrono::Duration::hours(10), 0.5);
    assert!(!expiry.is_expired());
    let copy = expiry.clone();
    assert!(!copy.is_expired(), "a clone keeps the expiration");
    expiry.set_expiration(Timestamp::now() + chrono::Duration::hours(-1), 0.8);
    assert!(expiry.is_expired());
    assert!(!copy.is_expired(), "the clone is independent");
}

#[tokio::test(flavor = "multi_thread")]
async fn endpoints_that_hang_up_are_errors_of_every_provider() {
    let down = Fake::start(|_| Resp::hang_up()).await;
    // web identity at STS
    let token_file = std::env::temp_dir().join(format!("s3client-web-identity-down-{}", std::process::id()));
    std::fs::write(&token_file, "jwt
").unwrap();
    let mut web = IAM::web_identity(EKSIdentity { token_file: token_file.to_str().unwrap().to_string(), role_arn: "arn:aws:iam::1:role/r".into(), role_session_name: "session".into() });
    web.endpoint = format!("http://{}", down.host());
    assert!(web.retrieve_in(&IamEnvironment::default()).is_err());
    std::fs::remove_file(&token_file).unwrap();
    // container credentials
    let container = IamEnvironment { container_full_uri: Some(format!("http://{}/creds", down.host())), ..Default::default() };
    assert!(IAM::default().retrieve_in(&container).is_err());
    // instance metadata: the role is listed, its document is not served
    let role_down = Fake::start(metadata_service(Resp::new(404), "role-a", Resp::hang_up())).await;
    assert!(iam_at(&role_down).retrieve_in(&IamEnvironment::default()).is_err());
}
