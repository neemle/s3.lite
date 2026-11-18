//! The principals of the identity tests: the root user, regular users with and without policies, temporary credentials of an
//! AssumeRole login (with and without a session policy) and service accounts of users, and a call signed as any of them.
use super::server::{Reply, ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};

pub const FORM: &str = "application/x-www-form-urlencoded";

/// A policy that allows every admin action and no S3 action: an administrator who is not the owner.
pub const ADMIN_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["admin:*"]}]}"#;

/// A policy that allows to read objects only.
pub const READ_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#;

/// The credentials a call is signed with.
#[derive(Clone, Debug)]
pub struct Who {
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
pub async fn send_as(server: &TestServer, who: &Who, method: &str, path: &str, body: &str) -> Reply {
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
pub async fn attach(server: &TestServer, user: &str, policy: &str) {
    let mapped = server.put(&format!("/api/v1/policy-mappings?policyName={policy}&userOrGroup={user}&isGroup=false"), "").await;
    assert_eq!(mapped.status, 200, "{}", mapped.text());
}

/// The server with the administrator `admin1` (every admin action), `alice` (read-write on objects), `bob` (no policy).
pub async fn start_with_users(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    let policy = server.put("/api/v1/policies/adminonly", ADMIN_POLICY).await;
    assert_eq!(policy.status, 200, "{}", policy.text());
    add_user(&server, "admin1", Some("adminonly")).await;
    add_user(&server, "alice", Some("readwrite")).await;
    add_user(&server, "bob", None).await;
    server
}

pub fn element(body: &str, name: &str) -> String {
    let open = format!("<{name}>");
    let start = body.find(&open).unwrap_or_else(|| panic!("no <{name}> in {body}")) + open.len();
    let end = body[start..].find('<').unwrap() + start;
    body[start..end].to_string()
}

/// The temporary credentials that `who` gets from AssumeRole, narrowed by the session policy when there is one.
pub async fn assume_role(server: &TestServer, who: &Who, session_policy: Option<&str>) -> Who {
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
pub async fn service_account(server: &TestServer, maker: &Who, body: serde_json::Value) -> Who {
    let reply = send_as(server, maker, "PUT", "/api/v1/service-accounts", &body.to_string()).await;
    assert_eq!(reply.status, 200, "{body}: {}", reply.text());
    let credentials = &reply.json()["credentials"];
    Who { access_key: credentials["accessKey"].as_str().unwrap().to_string(), secret_key: credentials["secretKey"].as_str().unwrap().to_string(), session_token: String::new() }
}
