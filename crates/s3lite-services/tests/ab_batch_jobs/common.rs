//! Helpers of the batch job tests: the identities a job can be submitted as and the context it runs in.
use anyhow::{Error, Result};
use async_trait::async_trait;
use s3lite_batch::batch_authz::{BatchAuthzRequest, BatchJobSubmitter, new_batch_job_submitter_with};
use s3lite_iam::AuthPorts;
use s3lite_notify::internal::event::target;
use s3lite_ports::hubs::iam::{CredentialLookup, ServiceAccountAdministration, TemporaryCredentials, UserAdministration};
use s3lite_request_auth::payload_hash;
use s3lite_s3client::pkg::credentials;
use s3lite_service_core::cmd::{AppState, AuthCtx, document, service};
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_service_core::cmd::hub_ports::{IamPeerBroadcast, PoolDecommissionControl};
use s3lite_services::cmd::iam_sys;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::cmd::endpoint::url;
use s3lite_types::reloc::iam::NewServiceAccountOpts;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types;
use s3lite_services::internal::auth;
use s3lite_services::pkg::policy;
use s3lite_testkit::services_server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};

pub fn auth_of(server: &TestServer) -> AuthCtx<'static> {
    AuthCtx::of(server.app)
}

pub fn root_credentials() -> auth::Credentials {
    auth::Credentials { access_key: ROOT_ACCESS_KEY.into(), secret_key: ROOT_SECRET_KEY.into(), ..Default::default() }
}

/// The policy document that allows the actions on the resources.
pub fn allow(actions: &[&str], resources: &[&str]) -> String {
    serde_json::json!({"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Action": actions, "Resource": resources}]}).to_string()
}

/// The submitter a job gets when the credentials start it.
pub fn submitter_of(server: &TestServer, credentials: &auth::Credentials) -> BatchJobSubmitter {
    new_batch_job_submitter_with(&auth_of(server), credentials).expect("submitter")
}

/// A user whose policy allows what a batch job does: list buckets, read, read tags and delete objects, write objects.
pub async fn job_user(server: &TestServer, access_key: &str) -> auth::Credentials {
    let document = allow(
        &["s3:ListBucket", "s3:ListBucketVersions", "s3:GetObject", "s3:GetObjectVersion", "s3:DeleteObject", "s3:DeleteObjectVersion", "s3:GetObjectTagging", "s3:GetObjectVersionTagging", "s3:PutObject"],
        &["arn:aws:s3:::*"],
    );
    server.add_user(access_key, &format!("{access_key}-secret-key"), Some(&document)).await
}

/// A service account of `parent` that inherits the policy of the parent, or carries the session policy.
pub async fn service_account(server: &TestServer, parent: &str, session_policy: Option<policy::Policy>) -> auth::Credentials {
    let iam_sys = server.app.iam.iam_sys.read().clone().unwrap();
    let options = NewServiceAccountOpts { session_policy, ..Default::default() };
    let (created, _) = iam_sys.new_service_account(&Ctx::background(), parent, Vec::new(), options).await.expect("service account");
    // the credential that was returned does not carry the claims of its token: the stored identity does
    let (identity, found) = iam_sys.check_key(&Ctx::background(), &created.access_key).await.expect("identity");
    assert!(found, "the service account is stored");
    identity.credentials
}

/// A temporary credential of `parent` (as the STS API stores one), with the policy of that name mapped to it.
pub async fn temporary_credentials(server: &TestServer, parent: &str, policy_name: &str, session_policy: Option<&str>) -> auth::Credentials {
    temporary_credentials_for(server, parent, policy_name, session_policy, 3600).await
}

/// The same for a credential that is valid for `lifetime_seconds`.
pub async fn temporary_credentials_for(server: &TestServer, parent: &str, policy_name: &str, session_policy: Option<&str>, lifetime_seconds: i64) -> auth::Credentials {
    let mut claims = serde_json::Map::new();
    claims.insert("exp".into(), serde_json::json!(s3lite_time::Timestamp::now().timestamp() + lifetime_seconds));
    claims.insert("parent".into(), serde_json::json!(parent));
    if let Some(document) = session_policy {
        use base64::Engine;
        claims.insert(policy::SESSION_POLICY_NAME.into(), serde_json::json!(base64::engine::general_purpose::STANDARD.encode(document)));
    }
    let name = format!("tmp{}", s3lite_time::Timestamp::now().timestamp_nanos_opt().unwrap_or_default() % 1_000_000_000);
    let mut credentials = auth::create_new_credentials_with_metadata(&name, "temporary-secret-key", &mut claims, ROOT_SECRET_KEY).expect("credentials");
    credentials.parent_user = parent.to_string();
    credentials.claims = claims.into_iter().collect();
    let iam_sys = server.app.iam.iam_sys.read().clone().unwrap();
    iam_sys.set_temp_user(&Ctx::background(), &credentials.access_key, credentials.clone(), policy_name).await.expect("temporary user");
    credentials
}

pub async fn disable_user(server: &TestServer, access_key: &str) {
    let iam_sys = server.app.iam.iam_sys.read().clone().unwrap();
    iam_sys.set_user_status(&Ctx::background(), access_key, admin_types::ACCOUNT_DISABLED).await.expect("status");
}

pub async fn delete_user(server: &TestServer, access_key: &str) {
    let iam_sys = server.app.iam.iam_sys.read().clone().unwrap();
    iam_sys.delete_user(&Ctx::background(), access_key, false).await.expect("delete");
}

/// A request to authorize: the action on the bucket (and object) of the job.
pub fn request(action: policy::Action, bucket: &str, object: &str) -> BatchAuthzRequest {
    BatchAuthzRequest { action, bucket: bucket.to_string(), object: object.to_string(), ..Default::default() }
}

/// The error of a result that must be one (`unwrap_err` needs the value type to be `Debug`, which the domain types are not).
pub trait Failure {
    fn failure(self) -> Error;
}

impl<Value> Failure for std::result::Result<Value, Error> {
    fn failure(self) -> Error {
        match self {
            Ok(_) => panic!("an error was expected"),
            Err(error) => error,
        }
    }
}

/// A fresh state in which no service is installed: nothing is initialized.
pub fn bare_state() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

/// A transport for the notification of a job: it answers every request with `status` and keeps what it was sent.
pub struct RecordingTransport {
    pub status: u16,
    pub seen: parking_lot::Mutex<Vec<(String, Vec<(String, String)>, Vec<u8>)>>,
}

impl RecordingTransport {
    pub fn answering(status: u16) -> std::sync::Arc<RecordingTransport> {
        std::sync::Arc::new(RecordingTransport { status, seen: parking_lot::Mutex::new(Vec::new()) })
    }
}

#[async_trait::async_trait]
impl s3lite_services::internal::http::RoundTripper for RecordingTransport {
    async fn round_trip_streaming(&self, request: ::http::Request<s3lite_services::internal::http::ReqBody>) -> Result<::http::Response<s3lite_services::internal::http::ReqBody>> {
        use tokio::io::AsyncReadExt;
        let (parts, body) = request.into_parts();
        let mut sent = Vec::new();
        s3lite_services::internal::http::body_reader(body).read_to_end(&mut sent).await?;
        let headers = parts.headers.iter().map(|(name, value)| (name.to_string(), String::from_utf8_lossy(value.as_bytes()).into_owned())).collect();
        self.seen.lock().push((parts.uri.to_string(), headers, sent));
        Ok(::http::Response::builder().status(self.status).body(s3lite_services::internal::http::full_body(bytes::Bytes::new())).unwrap())
    }
}

pub fn install_transport(server: &TestServer, transport: std::sync::Arc<RecordingTransport>) {
    *server.app.repl.remote_instance_transport.write().unwrap() = Some(transport);
}

/// The head of a request signed with SigV4 for `service` as the given credentials (access key, secret key, session token).
pub fn signed_head(method: &str, target: &str, body: &[u8], credentials: (&str, &str, &str), service: &str) -> ReqHead {
    use s3lite_s3client::signer::{SignParams, SignRequest, sign_v4_with};
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let pairs: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes()).map(|(key, value)| (key.into_owned(), value.into_owned())).collect();
    let payload_hash = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(body));
    let mut request = SignRequest { method: method.to_string(), host: "127.0.0.1:9000".to_string(), path: path.to_string(), query: pairs, headers: Vec::new() };
    request.set_header("x-amz-content-sha256", &payload_hash);
    let (access_key, secret_key, token) = credentials;
    sign_v4_with(&mut request, &SignParams::new(access_key, secret_key, token, "us-east-1"), service, &payload_hash, s3lite_time::Timestamp::now());
    let mut builder = ::http::Request::builder().method(method).uri(target).header("host", "127.0.0.1:9000");
    for (name, value) in &request.headers {
        builder = builder.header(name, value);
    }
    let (parts, ()) = builder.body(()).unwrap().into_parts();
    ReqHead::new(&parts.method, &parts.uri, &parts.headers, "127.0.0.1:5555", false)
}

/// The head of a request with no signature: method and target as the request line carries them.
pub fn request_head(method: &str, target: &str) -> ReqHead {
    let mut headers = ::http::HeaderMap::new();
    headers.insert(::http::header::HOST, "127.0.0.1:9000".parse().unwrap());
    ReqHead::new(&::http::Method::from_bytes(method.as_bytes()).unwrap(), &target.parse::<::http::Uri>().unwrap(), &headers, "10.0.0.1:1234", false)
}
