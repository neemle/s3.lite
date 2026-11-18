//! AssumeRole against a running server: the temporary credentials it answers, what they open, and what the call refuses.
use super::server::{Reply, ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};

const FORM: &str = "application/x-www-form-urlencoded";

async fn assume_role(server: &TestServer, form: &str) -> Reply {
    server.send_sts(server.call("POST", "/").body(form).for_service("sts", FORM)).await
}

fn element(body: &str, name: &str) -> String {
    let open = format!("<{name}>");
    let start = body.find(&open).unwrap_or_else(|| panic!("no <{name}> in {body}")) + open.len();
    let end = body[start..].find('<').unwrap() + start;
    body[start..end].to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_temporary_credentials_of_the_root_user_open_the_admin_api() {
    let server = TestServer::start("sts-assume").await;
    let reply = assume_role(&server, "Action=AssumeRole&Version=2011-06-15&DurationSeconds=3600").await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let body = reply.text();
    let (access, secret, token) = (element(&body, "AccessKeyId"), element(&body, "SecretAccessKey"), element(&body, "SessionToken"));
    assert_ne!(access, ROOT_ACCESS_KEY);
    assert_ne!(secret, ROOT_SECRET_KEY);

    let account = server.send(server.call("GET", "/api/v1/account").with_session_token(&access, &secret, &token)).await;
    assert_eq!(account.status, 200, "{}", account.text());
    assert_eq!(account.json()["AccountName"], ROOT_ACCESS_KEY, "a temporary credential is the account of its parent");
    let info = server.send(server.call("GET", &format!("/api/v1/temporary-accounts/{access}"))).await;
    assert_eq!(info.status, 200, "{}", info.text());
    let without_token = server.send(server.call("GET", "/api/v1/account").as_user(&access, &secret)).await;
    assert_eq!(without_token.status, 403, "a temporary credential needs its session token");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_policy_narrows_the_credentials() {
    let server = TestServer::start("sts-policy").await;
    let policy = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#;
    let form = format!("Action=AssumeRole&Version=2011-06-15&Policy={}", percent_encoding::utf8_percent_encode(policy, percent_encoding::NON_ALPHANUMERIC));
    let reply = assume_role(&server, &form).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let body = reply.text();
    let (access, secret, token) = (element(&body, "AccessKeyId"), element(&body, "SecretAccessKey"), element(&body, "SessionToken"));
    let session = server.call("GET", "/api/v1/users").with_session_token(&access, &secret, &token);
    assert_eq!(server.send(session).await.status, 403, "the session policy allows no admin action");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bad_assume_role_request_is_answered_with_its_reason() {
    let server = TestServer::start("sts-bad").await;
    let cases = [
        ("Action=AssumeRole&Version=2000-01-01", "Invalid STS API version"),
        ("Action=AssumeRole", "Invalid STS API version"),
        ("Action=Nothing&Version=2011-06-15", "Unsupported action"),
        ("Action=AssumeRole&Version=2011-06-15&DurationSeconds=10", "invalid token expiry"),
        ("Action=AssumeRole&Version=2011-06-15&DurationSeconds=many", ""),
        ("Action=AssumeRole&Version=2011-06-15&Policy=%7Bnot-json", "key must be a string"),
    ];
    for (form, message) in cases {
        let reply = assume_role(&server, form).await;
        assert_eq!(reply.status / 100, 4, "{form}: {}", reply.text());
        assert!(reply.text().contains(message), "{form}: {}", reply.text());
    }
    let wrong = server.send_sts(server.call("POST", "/").body("Action=AssumeRole&Version=2011-06-15").as_user(ROOT_ACCESS_KEY, "wrong-secret-12345").for_service("sts", FORM)).await;
    assert_eq!(wrong.status / 100, 4, "{}", wrong.text());
}
