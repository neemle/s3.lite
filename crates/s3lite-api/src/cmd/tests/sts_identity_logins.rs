//! The logins of the STS API that the server answers with a plugin or a certificate: the custom token login against an
//! authentication plugin (an HTTP endpoint of the test), and the login with a client certificate of a TLS connection.
use super::server::{Reply, TestServer};
use s3lite_testkit::http_server::{HttpServer, Resp};
use s3lite_testkit::ldap_server::tls;
use serde_json::json;

fn element(body: &str, name: &str) -> String {
    let open = format!("<{name}>");
    let start = body.find(&open).unwrap_or_else(|| panic!("no <{name}> in {body}")) + open.len();
    let end = body[start..].find('<').unwrap() + start;
    body[start..end].to_string()
}

fn error_message(text: &str) -> String {
    text.split("<Message>").nth(1).and_then(|rest| rest.split("</Message>").next()).unwrap_or_default().to_string()
}

/// A server whose identity plugin asks the HTTP server of the test, which answers by the token it is given.
async fn start_with_plugin(tag: &str) -> (TestServer, HttpServer, String) {
    let plugin = HttpServer::start(|_, request| match request.query("token").as_deref() {
        Some("good") => Resp::json(200, &json!({"user": "carol", "maxValiditySeconds": 3600, "claims": {"dept": "eng"}})),
        Some("no-user") => Resp::json(200, &json!({"user": "", "maxValiditySeconds": 3600, "claims": {}})),
        Some("denied") => Resp::json(403, &json!({"reason": "no entry for the token"})),
        _ => Resp::text(500, "broken"),
    });
    let server = TestServer::start_configured(tag, &[format!("identity_plugin url={}/authn role_policy=readwrite", plugin.base())]).await;
    let plugin_state = server.app.iam.authn_plugin().expect("the identity plugin is configured");
    let arn = plugin_state.get_role_info().keys().next().expect("one role").string();
    (server, plugin, arn)
}

fn custom_token_form(token: &str, arn: &str, extra: &str) -> String {
    format!("Action=AssumeRoleWithCustomToken&Version=2011-06-15&Token={token}&RoleArn={arn}{extra}")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_plugin_that_knows_a_token_gives_its_user_temporary_credentials() {
    let (server, plugin, arn) = start_with_plugin("sts-custom-token").await;
    let reply = server.send_unsigned_sts_query(&custom_token_form("good", &arn, "&DurationSeconds=1800"), None).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let body = reply.text();
    assert_eq!(element(&body, "AssumedUser"), "custom:carol");
    let (access_key, secret_key, session_token) = (element(&body, "AccessKeyId"), element(&body, "SecretAccessKey"), element(&body, "SessionToken"));
    let account = server.send(server.call("GET", "/api/v1/account").with_session_token(&access_key, &secret_key, &session_token)).await;
    assert_eq!(account.status, 200, "{}", account.text());
    assert_eq!(plugin.requests().iter().filter(|request| request.query("token").as_deref() == Some("good")).count(), 1);
    let longer_than_allowed = server.send_unsigned_sts_query(&custom_token_form("good", &arn, "&DurationSeconds=999999"), None).await;
    assert_eq!(longer_than_allowed.status, 200, "the plugin's maximum applies: {}", longer_than_allowed.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_custom_token_login_is_refused_with_the_reason_of_the_plugin_or_of_the_request() {
    let (server, _plugin, arn) = start_with_plugin("sts-custom-refused").await;
    let cases = [
        ("the plugin denies", custom_token_form("denied", &arn, ""), 500, "no entry for the token"),
        ("no user", custom_token_form("no-user", &arn, ""), 500, "A valid user was not returned by the authenticator."),
        ("a plugin that breaks", custom_token_form("other", &arn, ""), 400, "Invalid status code 500 from auth plugin"),
        ("no token", custom_token_form("", &arn, ""), 400, "Invalid empty `Token` parameter provided"),
        ("a duration that is no number", custom_token_form("good", &arn, "&DurationSeconds=soon"), 400, "Invalid requested duration: soon"),
        ("an unknown role", custom_token_form("good", "arn:s3lite:iam:::role/nobody", ""), 400, "RoleARN arn:s3lite:iam:::role/nobody is not defined."),
        ("a role that is no ARN", custom_token_form("good", "role", ""), 400, "RoleARN parse err"),
        ("another action", "Action=AssumeRoleWithWebIdentity&Version=2011-06-15&Token=good".to_string(), 404, "requested API does not exist"),
    ];
    for (what, form, status, message) in cases {
        let reply = server.send_unsigned_sts_query(&form, None).await;
        assert_eq!(reply.status, status, "{what}: {}", reply.text());
        assert!(reply.text().contains(message), "{what}: {}", reply.text());
    }
}

async fn with_certificates(server: &TestServer, query: &str, certificates: Vec<Vec<u8>>) -> Reply {
    server.send_unsigned_sts_query(query, Some(certificates)).await
}

fn certificate_form() -> &'static str {
    "Action=AssumeRoleWithCertificate&Version=2011-06-15"
}

fn enable_certificate_logins(server: &TestServer, skip_verify: bool) {
    let mut config = server.app.iam.iam_sys.sts_tls_config().write();
    config.enabled = true;
    config.insecure_skip_verify = skip_verify;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_certificate_of_a_trusted_ca_logs_in_as_its_common_name() {
    let server = TestServer::start("sts-certificate").await;
    let policy = server.put("/api/v1/policies/client-user", super::identity_world::ADMIN_POLICY).await;
    assert_eq!(policy.status, 200, "{}", policy.text());
    enable_certificate_logins(&server, false);
    *server.app.cells.rt.root_c_as.write() = Some(std::sync::Arc::new(vec![tls::client_certificate("ca")]));
    let reply = with_certificates(&server, &format!("{}&DurationSeconds=900", certificate_form()), vec![tls::client_certificate("client"), tls::client_certificate("ca")]).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let body = reply.text();
    let (access_key, secret_key, session_token) = (element(&body, "AccessKeyId"), element(&body, "SecretAccessKey"), element(&body, "SessionToken"));
    let info = server.get(&format!("/api/v1/temporary-accounts/{access_key}")).await;
    assert_eq!(info.status, 200, "{}", info.text());
    assert!(info.text().contains("tls"), "the parent of the credentials is the certificate user: {}", info.text());
    let session = server.send(server.call("GET", "/api/v1/users").with_session_token(&access_key, &secret_key, &session_token)).await;
    assert_eq!(session.status, 200, "the policy of the certificate is the one named like its common name: {}", session.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_certificate_login_is_refused_for_every_certificate_that_does_not_qualify() {
    let server = TestServer::start("sts-certificate-refused").await;
    let form = certificate_form();
    let disabled = with_certificates(&server, form, vec![tls::client_certificate("client")]).await;
    assert!(error_message(&disabled.text()).contains("is disabled"), "{}", disabled.text());
    enable_certificate_logins(&server, false);
    let no_tls = server.send_unsigned_sts_query(form, None).await;
    assert!(error_message(&no_tls.text()).contains("No TLS connection attempt"), "{}", no_tls.text());
    let none = with_certificates(&server, form, Vec::new()).await;
    assert!(error_message(&none.text()).contains("No client certificate provided"), "{}", none.text());
    let two = with_certificates(&server, form, vec![tls::client_certificate("client"), tls::client_certificate("nocn")]).await;
    assert!(error_message(&two.text()).contains("More than one client certificate provided"), "{}", two.text());
    let too_many_authorities = with_certificates(&server, form, std::iter::once(tls::client_certificate("client")).chain(std::iter::repeat_n(tls::client_certificate("ca"), 11)).collect()).await;
    assert!(error_message(&too_many_authorities.text()).contains("more than 10 intermediate CAs"), "{}", too_many_authorities.text());
    let unparsable = with_certificates(&server, form, vec![b"not a certificate".to_vec()]).await;
    assert!(error_message(&unparsable.text()).contains("No client certificate provided"), "{}", unparsable.text());
    let untrusted = with_certificates(&server, form, vec![tls::client_certificate("client")]).await;
    assert_eq!(untrusted.status, 400, "no root trusts the certificate: {}", untrusted.text());

    enable_certificate_logins(&server, true);
    let server_certificate = with_certificates(&server, form, vec![tls::server_certificate()]).await;
    assert!(error_message(&server_certificate.text()).contains("not valid for client authentication"), "{}", server_certificate.text());
    let no_name = with_certificates(&server, form, vec![tls::client_certificate("nocn")]).await;
    assert!(error_message(&no_name.text()).contains("subject CN cannot be empty"), "{}", no_name.text());
    let unverified = with_certificates(&server, &format!("{form}&DurationSeconds=1"), vec![tls::client_certificate("client")]).await;
    assert_eq!(unverified.status, 400, "the duration is below the minimum: {}", unverified.text());
}
