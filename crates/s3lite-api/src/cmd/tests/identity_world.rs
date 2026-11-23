//! The principals of the identity tests: the root user, regular users with and without policies, temporary credentials of an
//! AssumeRole login (with and without a session policy) and service accounts of users, and a call signed as any of them.
use s3lite_services::cmd::iam_system;
use super::server::{Reply, ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use crate::cmd::peer_rest_server::reply;
use s3lite_config::internal::config::drive;
use s3lite_policy::domain::policy;
use s3lite_ports::hubs::iam::IdentityProviderSettings;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_s3client::pkg::credentials;
use s3lite_services::cmd::{
    AuthCtx, AuthPorts, IamHandle, PoolDecommissionControl, SrDepsPorts, document,
    new_iam_sys_with,
};
use s3lite_xl_storage::cmd::open;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use std::sync::Arc;

pub(crate) const FORM: &str = "application/x-www-form-urlencoded";

/// A policy that allows every admin action and no S3 action: an administrator who is not the owner.
pub(crate) const ADMIN_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["admin:*"]}]}"#;

/// A policy that allows to read objects only.
pub(crate) const READ_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#;

/// The credentials a call is signed with.
#[derive(Clone, Debug)]
pub(crate) struct Who {
    pub access_key: String,
    pub secret_key: String,
    pub session_token: String,
}

impl Who {
    pub fn root() -> Who {
        Who { access_key: ROOT_ACCESS_KEY.to_string(), secret_key: ROOT_SECRET_KEY.to_string(), session_token: String::new() }
    }

    /// The secret key of a user made by [`add_user`].
    pub fn user(access_key: &str) -> Who {
        Who { access_key: access_key.to_string(), secret_key: format!("{access_key}-secret-123"), session_token: String::new() }
    }
}

/// The reply to a call that `who` signs.
pub(crate) async fn send_as(server: &TestServer, who: &Who, method: &str, path: &str, body: &str) -> Reply {
    server.send(server.call(method, path).body(body).with_session_token(&who.access_key, &who.secret_key, &who.session_token)).await
}

/// A regular user named `name` (secret `<name>-secret-123`), with the policy of the given name attached when there is one.
pub async fn add_user(server: &TestServer, name: &str, policy: Option<&str>) -> Who {
    let who = Who::user(name);
    let created = server.put(&format!("/api/v1/users/{name}"), format!(r#"{{"secretKey":"{}","status":"enabled"}}"#, who.secret_key)).await;
    assert_eq!(created.status, 200, "{}", created.text());
    if let Some(policy) = policy {
        attach(server, name, policy).await;
    }
    who
}

/// Attaches the policy to the user.
pub(crate) async fn attach(server: &TestServer, user: &str, policy: &str) {
    let mapped = server.put(&format!("/api/v1/policy-mappings?policyName={policy}&userOrGroup={user}&isGroup=false"), "").await;
    assert_eq!(mapped.status, 200, "{}", mapped.text());
}

/// The server with the administrator `admin1` (every admin action), `alice` (read-write on objects), `bob` (no policy).
pub(crate) async fn start_with_users(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    let policy = server.put("/api/v1/policies/adminonly", ADMIN_POLICY).await;
    assert_eq!(policy.status, 200, "{}", policy.text());
    add_user(&server, "admin1", Some("adminonly")).await;
    add_user(&server, "alice", Some("readwrite")).await;
    add_user(&server, "bob", None).await;
    server
}

pub(crate) fn element(body: &str, name: &str) -> String {
    let open = format!("<{name}>");
    let start = body.find(&open).unwrap_or_else(|| panic!("no <{name}> in {body}")) + open.len();
    let end = body[start..].find('<').unwrap() + start;
    body[start..end].to_string()
}

/// The temporary credentials that `who` gets from AssumeRole, narrowed by the session policy when there is one.
pub(crate) async fn assume_role(server: &TestServer, who: &Who, session_policy: Option<&str>) -> Who {
    let mut form = "Action=AssumeRole&Version=2011-06-15".to_string();
    if let Some(policy) = session_policy {
        form.push_str(&format!("&Policy={}", percent_encoding::utf8_percent_encode(policy, percent_encoding::NON_ALPHANUMERIC)));
    }
    let reply = server.send_sts(server.call("POST", "/").body(form).with_session_token(&who.access_key, &who.secret_key, &who.session_token).for_service("sts", FORM)).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let body = reply.text();
    Who { access_key: element(&body, "AccessKeyId"), secret_key: element(&body, "SecretAccessKey"), session_token: element(&body, "SessionToken") }
}

/// The service account that `maker` creates with the request body (an access key and a secret key are given to it when the
/// body names none of them).
pub(crate) async fn service_account(server: &TestServer, maker: &Who, body: serde_json::Value) -> Who {
    let reply = send_as(server, maker, "PUT", "/api/v1/service-accounts", &body.to_string()).await;
    assert_eq!(reply.status, 200, "{body}: {}", reply.text());
    let credentials = &reply.json()["credentials"];
    Who { access_key: credentials["accessKey"].as_str().unwrap().to_string(), secret_key: credentials["secretKey"].as_str().unwrap().to_string(), session_token: String::new() }
}

/// The IAM of the server starts over and has no documents (it was not loaded), but keeps the identity providers it was given: the
/// calls that need the documents answer that the server is not initialized.
pub(crate) fn iam_without_documents(server: &TestServer) {
    let old = iam_system(&server.app.iam);
    server.app.iam.iam_sys.write().take();
    let fresh = new_iam_sys_with(AuthCtx::of(server.app));
    *fresh.ldap_config.write() = std::mem::take(&mut *old.ldap_config.write());
    *fresh.open_id_config.write() = std::mem::take(&mut *old.open_id_config.write());
    *fresh.users_sys_type.write() = old.users_sys_type.read().clone();
    *server.app.iam.iam_sys.write() = Some(Arc::new(fresh) as Arc<dyn IamHandle>);
}

/// A document of the IAM that cannot be read, where no document was stored before (on every drive).
pub(crate) fn plant_unreadable_document(server: &TestServer, document: &str) {
    plant_unreadable_config(server, &format!("iam/{document}"));
}

/// A document of the config of the server (a path below `config`) that cannot be read (on every drive).
pub(crate) fn plant_unreadable_config(server: &TestServer, document: &str) {
    for drive in server.app.infra.drives.snapshot().into_iter().flatten() {
        let directory = std::path::Path::new(&drive.endpoint().path).join(".s3lite.sys/config").join(document);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("xl.meta"), b"garbage").unwrap();
    }
}

/// Three of the four drives go away: nothing can be written, nor read from the drives.
pub(crate) async fn lose_drives(server: &TestServer) {
    let drives: Vec<String> = server.app.infra.drives.snapshot().into_iter().flatten().map(|drive| drive.endpoint().path.clone()).collect();
    for drive in drives.iter().take(3) {
        std::fs::remove_dir_all(drive).unwrap();
    }
    // the node notices the loss when it lists its buckets
    for _ in 0..100 {
        if server.get("/api/v1/account").await.status != 200 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("the node did not notice that it lost its drives");
}

/// Two of the four drives go away: what is stored can still be read, and nothing can be written.
pub(crate) fn lose_two_drives(server: &TestServer) {
    for drive in server.app.infra.drives.snapshot().into_iter().flatten().take(2) {
        std::fs::remove_dir_all(&drive.endpoint().path).unwrap();
    }
}
