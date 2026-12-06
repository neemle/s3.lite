//! The OpenID Connect identity provider against an in-process provider (discovery, key set, signed ID tokens): the web
//! identity and client grants logins by claim and by role, what each refusal says, and the listing of the access keys that
//! the logins made.
use super::server::{Reply, TestServer};
use s3lite_testkit::oidc_provider::Idp;
use serde_json::json;

const CLIENT_ID: &str = "claim-client";
const ROLE_CLIENT_ID: &str = "role-client";

/// The config lines of two providers: one that takes the policy from a claim of the token, and one that maps its logins to
/// the policy of a role.
fn identity_lines(idp: &Idp) -> Vec<String> {
    let url = idp.config_url();
    vec![
        format!("identity_openid config_url={url} client_id={CLIENT_ID} client_secret=secret claim_name=policy user_id_claim=sub user_readable_claim=email"),
        format!("identity_openid:corp config_url={url} client_id={ROLE_CLIENT_ID} client_secret=secret role_policy=readwrite"),
    ]
}

async fn start(tag: &str) -> (TestServer, Idp) {
    let idp = Idp::start();
    let server = TestServer::start_configured(tag, &identity_lines(&idp)).await;
    (server, idp)
}

fn element(body: &str, name: &str) -> String {
    let open = format!("<{name}>");
    let start = body.find(&open).unwrap_or_else(|| panic!("no <{name}> in {body}")) + open.len();
    let end = body[start..].find('<').unwrap() + start;
    body[start..end].to_string()
}

fn error_code(reply: &Reply) -> String {
    reply.text().split("<Code>").nth(1).and_then(|rest| rest.split("</Code>").next()).unwrap_or_default().to_string()
}

fn claims(idp: &Idp, client_id: &str, extra: serde_json::Value) -> serde_json::Value {
    let mut claims = json!({"sub": "user-1", "iss": idp.srv.base(), "aud": client_id, "exp": chrono::Utc::now().timestamp() + 3600, "email": "user-1@example.org"});
    claims.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    claims
}

async fn web_identity(server: &TestServer, token: &str, extra: &str) -> Reply {
    server.send_unsigned_sts(&format!("Action=AssumeRoleWithWebIdentity&Version=2011-06-15&WebIdentityToken={token}{extra}")).await
}

async fn role_arn(server: &TestServer) -> String {
    let listed = server.get("/api/v1/identity-providers/openid").await;
    assert_eq!(listed.status, 200, "{}", listed.text());
    let items = listed.json();
    let corp = items.as_array().unwrap().iter().find(|item| item["name"] == "corp").unwrap_or_else(|| panic!("no corp config in {items}"));
    corp["roleARN"].as_str().unwrap_or_else(|| panic!("no roleARN in {corp}")).to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_configs_of_the_provider_are_listed_with_their_role() {
    let (server, idp) = start("openid-config").await;
    let listed = server.get("/api/v1/identity-providers/openid").await;
    assert_eq!(listed.status, 200, "{}", listed.text());
    let names: Vec<String> = listed.json().as_array().unwrap().iter().map(|item| item["name"].as_str().unwrap().to_string()).collect();
    assert!(names.contains(&"corp".to_string()) && names.contains(&"_".to_string()), "{names:?}");
    assert!(role_arn(&server).await.starts_with("arn:"), "the role ARN of a role provider");
    let info = server.get("/api/v1/identity-providers/openid/corp").await;
    assert_eq!(info.status, 200, "{}", info.text());
    assert!(info.text().contains(&idp.config_url()), "{}", info.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_with_a_policy_claim_logs_in_by_web_identity_and_by_client_grants() {
    let (server, idp) = start("openid-claim").await;
    let token = idp.token(claims(&idp, CLIENT_ID, json!({"policy": "readwrite"})));
    let reply = web_identity(&server, &token, "").await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let body = reply.text();
    assert_eq!(element(&body, "SubjectFromWebIdentityToken"), "user-1");
    let (access_key, secret_key, session_token) = (element(&body, "AccessKeyId"), element(&body, "SecretAccessKey"), element(&body, "SessionToken"));
    let account = server.send(server.call("GET", "/api/v1/account").with_session_token(&access_key, &secret_key, &session_token)).await;
    assert_eq!(account.status, 200, "{}", account.text());

    let grants = server.send_unsigned_sts(&format!("Action=AssumeRoleWithClientGrants&Version=2011-06-15&Token={token}&DurationSeconds=900")).await;
    assert_eq!(grants.status, 200, "{}", grants.text());
    assert_eq!(element(&grants.text(), "SubjectFromToken"), "user-1");

    let listed = server.get("/api/v1/openid/access-keys?listType=sts-only&allConfigs=true&all=true").await;
    assert_eq!(listed.status, 200, "{}", listed.text());
    let configs = listed.json();
    let users = configs.as_array().unwrap().iter().flat_map(|config| config["users"].as_array().cloned().unwrap_or_default()).collect::<Vec<_>>();
    assert_eq!(users.len(), 1, "both logins are of one user: {configs}");
    assert_eq!(users[0]["ID"], "user-1", "{configs}");
    assert_eq!(users[0]["readableName"], "user-1@example.org", "{configs}");
    assert_eq!(users[0]["stsKeys"].as_array().unwrap().len(), 2, "{configs}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_of_the_role_provider_logs_in_with_the_role_arn() {
    let (server, idp) = start("openid-role").await;
    let arn = role_arn(&server).await;
    let token = idp.token(claims(&idp, ROLE_CLIENT_ID, json!({})));
    let reply = web_identity(&server, &token, &format!("&RoleArn={arn}")).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let unknown_arn = web_identity(&server, &token, "&RoleArn=arn:s3lite:iam:::role/nobody").await;
    assert_eq!(unknown_arn.status, 400, "a claim provider is configured too: the ARN is ignored and the token's client is not its own: {}", unknown_arn.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_access_keys_of_the_logins_are_listed_for_the_named_users_and_config() {
    let (server, idp) = start("openid-listing").await;
    let arn = role_arn(&server).await;
    let claim_token = idp.token(claims(&idp, CLIENT_ID, json!({"policy": "readwrite"})));
    assert_eq!(web_identity(&server, &claim_token, "").await.status, 200);
    let role_token = idp.token(claims(&idp, ROLE_CLIENT_ID, json!({"sub": "user-2"})));
    assert_eq!(web_identity(&server, &role_token, &format!("&RoleArn={arn}")).await.status, 200);

    let corp = server.get("/api/v1/openid/access-keys?listType=all&configName=corp&all=true").await;
    assert_eq!(corp.status, 200, "{}", corp.text());
    assert_eq!(corp.json().as_array().unwrap().len(), 1, "{}", corp.text());
    let named = server.get("/api/v1/openid/access-keys?listType=all&allConfigs=true&users=nobody").await;
    assert_eq!(named.status, 200, "{}", named.text());
    let service_only = server.get("/api/v1/openid/access-keys?listType=svcacc-only&allConfigs=true&all=true").await;
    assert_eq!(service_only.status, 200, "{}", service_only.text());
    let refused = [
        ("listType=all&all=true&users=a", 400),
        ("listType=weird&all=true&allConfigs=true", 400),
        ("listType=all&all=true&configName=nosuchconfig", 400),
    ];
    for (query, status) in refused {
        let reply = server.get(&format!("/api/v1/openid/access-keys?{query}")).await;
        assert_eq!(reply.status, status, "{query}: {}", reply.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_that_does_not_validate_is_answered_with_its_reason() {
    let (server, idp) = start("openid-refused").await;
    let expired = idp.token(claims(&idp, CLIENT_ID, json!({"policy": "readwrite", "exp": chrono::Utc::now().timestamp() - 600})));
    let wrong_audience = idp.token(claims(&idp, "someone-else", json!({"policy": "readwrite"})));
    let no_policy = idp.token(claims(&idp, CLIENT_ID, json!({})));
    let unknown_policy = idp.token(claims(&idp, CLIENT_ID, json!({"policy": "nosuchpolicy"})));
    let no_subject = idp.token(json!({"iss": idp.srv.base(), "aud": CLIENT_ID, "exp": chrono::Utc::now().timestamp() + 3600, "policy": "readwrite"}));
    let wrong_key = idp.token_with_kid(claims(&idp, CLIENT_ID, json!({"policy": "readwrite"})), "unknown-key");
    let cases = [
        ("expired", expired.clone(), "", 400, "InvalidParameterValue"),
        ("wrong audience", wrong_audience, "", 400, "InvalidParameterValue"),
        ("no policy claim", no_policy, "", 400, "InvalidParameterValue"),
        ("unknown policy", unknown_policy, "", 400, "InvalidParameterValue"),
        ("no subject", no_subject, "", 400, "InvalidParameterValue"),
        ("unknown key", wrong_key, "", 400, "InvalidParameterValue"),
        ("garbage", "not.a.token".to_string(), "", 400, "InvalidParameterValue"),
        ("bad duration", idp.token(claims(&idp, CLIENT_ID, json!({"policy": "readwrite"}))), "&DurationSeconds=5", 400, "InvalidParameterValue"),
        ("bad session policy", idp.token(claims(&idp, CLIENT_ID, json!({"policy": "readwrite"}))), "&Policy=%7Bnot-json", 400, "InvalidParameterValue"),
    ];
    for (what, token, extra, status, code) in cases {
        let reply = web_identity(&server, &token, extra).await;
        assert_eq!((reply.status, error_code(&reply).as_str()), (status, code), "{what}: {}", reply.text());
    }
    let expired_grant = server.send_unsigned_sts(&format!("Action=AssumeRoleWithClientGrants&Version=2011-06-15&Token={expired}")).await;
    assert!(expired_grant.text().contains("Token is expired"), "{}", expired_grant.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_logins_with_the_parameters_in_the_query_are_answered_like_the_form_posts() {
    let (server, idp) = start("openid-query").await;
    let token = idp.token(claims(&idp, CLIENT_ID, json!({"policy": "readwrite"})));
    let web = server.send_unsigned_sts_query(&format!("Action=AssumeRoleWithWebIdentity&Version=2011-06-15&WebIdentityToken={token}"), None).await;
    assert_eq!(web.status, 200, "{}", web.text());
    assert_eq!(element(&web.text(), "SubjectFromWebIdentityToken"), "user-1");
    let grants = server.send_unsigned_sts_query(&format!("Action=AssumeRoleWithClientGrants&Version=2011-06-15&Token={token}"), None).await;
    assert_eq!(grants.status, 200, "{}", grants.text());
    assert_eq!(element(&grants.text(), "SubjectFromToken"), "user-1");
}
