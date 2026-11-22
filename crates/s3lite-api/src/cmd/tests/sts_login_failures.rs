//! What the logins of the STS API answer when their request, their role or the server fails them: forms that do not parse or whose
//! version or action is not the route's, roles whose policy is not defined or denies the login, an authorization plugin that
//! decides instead of the policies, and a server that cannot sign or store the credentials.
use s3lite_services::cmd::{iam_system, site_replication_system};
use super::identity_world::{FORM, Who, lose_two_drives, plant_unreadable_document, start_with_users};
use super::server::{Reply, TestServer};
use s3lite_testkit::http_server::{HttpServer, Resp};
use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use s3lite_testkit::ldap_server::standard_directory::{self, GROUPS, PEOPLE, SVC_DN, SVC_PW};
use s3lite_testkit::ldap_server::tls;
use s3lite_testkit::oidc_provider::Idp;
use serde_json::json;

const CLIENT_ID: &str = "claim-client";
const ROLE_CLIENT_ID: &str = "role-client";
const GHOST_CLIENT_ID: &str = "ghost-client";
const BROKEN_CLIENT_ID: &str = "broken-client";
const DENY_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Deny","Action":["sts:AssumeRoleWithWebIdentity"],"Resource":["*"]}]}"#;

fn error_code(reply: &Reply) -> String {
    reply.text().split("<Code>").nth(1).and_then(|rest| rest.split("</Code>").next()).unwrap_or_default().to_string()
}

fn error_message(reply: &Reply) -> String {
    reply.text().split("<Message>").nth(1).and_then(|rest| rest.split("</Message>").next()).unwrap_or_default().to_string()
}

fn claims(idp: &Idp, client_id: &str, extra: serde_json::Value) -> serde_json::Value {
    let mut claims = json!({"sub": "user-1", "iss": idp.srv.base(), "aud": client_id, "exp": chrono::Utc::now().timestamp() + 3600});
    claims.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    claims
}

fn ldap_line(directory: &LdapServer) -> String {
    format!(
        "identity_ldap server_addr={} server_insecure=on lookup_bind_dn=\"{SVC_DN}\" lookup_bind_password={SVC_PW} user_dn_search_base_dn=\"{PEOPLE}\" user_dn_search_filter=\"(uid=%s)\" \
         group_search_base_dn=\"{GROUPS}\" group_search_filter=\"(&(objectClass=groupOfNames)(member=%d))\"",
        directory.addr()
    )
}

/// The identity providers of the tests: a claim provider, a role provider with a policy and one whose policy is not defined, LDAP.
struct Identities {
    idp: Idp,
    directory: LdapServer,
}

impl Identities {
    fn start() -> Identities {
        Identities { idp: Idp::start(), directory: LdapServer::dir(standard_directory::standard()) }
    }

    fn lines(&self) -> Vec<String> {
        let url = self.idp.config_url();
        vec![
            format!("identity_openid config_url={url} client_id={CLIENT_ID} client_secret=secret claim_name=policy user_id_claim=sub"),
            format!("identity_openid:corp config_url={url} client_id={ROLE_CLIENT_ID} client_secret=secret role_policy=readwrite"),
            format!("identity_openid:ghost config_url={url} client_id={GHOST_CLIENT_ID} client_secret=secret role_policy=nosuchpolicy"),
            format!("identity_openid:broken config_url={url} client_id={BROKEN_CLIENT_ID} client_secret=secret role_policy=brokenpolicy"),
            ldap_line(&self.directory),
        ]
    }

    fn claim_token(&self, policy: &str) -> String {
        self.idp.token(claims(&self.idp, CLIENT_ID, json!({"policy": policy})))
    }
}

async fn role_arn(server: &TestServer, name: &str) -> String {
    let listed = server.get("/api/v1/identity-providers/openid").await.json();
    let config = listed.as_array().unwrap().iter().find(|item| item["name"] == name).unwrap_or_else(|| panic!("no {name} config in {listed}"));
    config["roleARN"].as_str().unwrap_or_else(|| panic!("no roleARN in {config}")).to_string()
}

async fn web_identity(server: &TestServer, token: &str, extra: &str) -> Reply {
    server.send_unsigned_sts(&format!("Action=AssumeRoleWithWebIdentity&Version=2011-06-15&WebIdentityToken={token}{extra}")).await
}

async fn ldap_login(server: &TestServer) -> Reply {
    server.send_unsigned_sts("Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15&LDAPUsername=alice&LDAPPassword=alicepw").await
}

async fn assume_role(server: &TestServer) -> Reply {
    server.send_sts(server.call("POST", "/").body("Action=AssumeRole&Version=2011-06-15").for_service("sts", FORM)).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_whose_form_version_or_action_is_not_the_routes_is_refused_by_the_login() {
    let server = TestServer::start("sts-forms").await;
    let ldap_query = "Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15&LDAPUsername=alice&LDAPPassword=alicepw";
    // a value of the body wins over the value of the query that the route was chosen by
    let cases = [
        ("a version of the body", server.send_sts(server.call("POST", &format!("/?{ldap_query}")).body("Version=1999").for_service("sts", FORM)).await, 400, "MissingParameter", "Invalid STS API version 1999"),
        ("an action of the body", server.send_sts(server.call("POST", &format!("/?{ldap_query}")).body("Action=AssumeRoleWithWebIdentity").for_service("sts", FORM)).await, 400, "InvalidParameterValue", "Unsupported action AssumeRoleWithWebIdentity"),
        ("a malformed form of web identity", server.send_unsigned_sts("Action=AssumeRoleWithWebIdentity&Version=2011-06-15&bad=%zz").await, 400, "InvalidParameterValue", "invalid URL escape"),
        ("a malformed query of ldap", server.send_unsigned_sts_query(&format!("{ldap_query}&bad=%zz"), None).await, 400, "InvalidParameterValue", "invalid URL escape"),
        ("a malformed query of a certificate", server.send_unsigned_sts_query("Action=AssumeRoleWithCertificate&Version=2011-06-15&bad=%zz", None).await, 400, "InvalidParameterValue", "invalid URL escape"),
        ("a malformed query of a custom token", server.send_unsigned_sts_query("Action=AssumeRoleWithCustomToken&Version=2011-06-15&bad=%zz", None).await, 400, "InvalidParameterValue", "invalid URL escape"),
        ("a version that is not the API's", server.send_unsigned_sts("Action=AssumeRoleWithWebIdentity&Version=1999&WebIdentityToken=a.b.c").await, 400, "MissingParameter", "Invalid STS API version 1999"),
        ("an ldap login without a password", server.send_unsigned_sts("Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15&LDAPUsername=alice&LDAPPassword=").await, 400, "MissingParameter", "cannot be empty"),
        ("a role that is not known without a claim provider", web_identity(&server, "a.b.c", "&RoleArn=arn:minio:iam:::role/nobody").await, 400, "InvalidParameterValue", "Error processing RoleArn parameter"),
        ("a custom token without a plugin", server.send_unsigned_sts_query("Action=AssumeRoleWithCustomToken&Version=2011-06-15&Token=t&RoleArn=arn:minio:iam:::role/x", None).await, 503, "STSNotInitialized", "is disabled"),
    ];
    for (what, reply, status, code, message) in cases {
        assert_eq!((reply.status, error_code(&reply).as_str()), (status, code), "{what}: {}", reply.text());
        assert!(error_message(&reply).contains(message), "{what}: {}", reply.text());
    }
    let not_a_form = server.send_sts(server.call("POST", "/").body("Action=AssumeRole").for_service("sts", "text/plain")).await;
    assert_eq!(not_a_form.status, 404, "a body that is no form is no STS call: {}", not_a_form.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_role_without_a_defined_policy_or_a_policy_that_denies_the_login_refuses_it() {
    let identities = Identities::start();
    let server = TestServer::start_configured("sts-roles", &identities.lines()).await;
    let ghost_arn = role_arn(&server, "ghost").await;
    let ghost_token = identities.idp.token(claims(&identities.idp, GHOST_CLIENT_ID, json!({})));
    let undefined = web_identity(&server, &ghost_token, &format!("&RoleArn={ghost_arn}")).await;
    assert_eq!((undefined.status, error_code(&undefined).as_str()), (400, "InvalidParameterValue"), "{}", undefined.text());
    assert!(error_message(&undefined).contains("None of the given policies (`nosuchpolicy`) are defined"), "{}", undefined.text());

    let policy = server.put("/api/v1/policies/denysts", DENY_POLICY).await;
    assert_eq!(policy.status, 200, "{}", policy.text());
    let denied = web_identity(&server, &identities.claim_token("denysts"), "").await;
    assert_eq!((denied.status, error_code(&denied).as_str()), (403, "AccessDenied"), "{}", denied.text());
    assert!(error_message(&denied).contains("this user does not have enough permission"), "{}", denied.text());
}

/// A policy plugin that allows every action.
fn allowing_plugin() -> HttpServer {
    HttpServer::start(|_, _| Resp::json(200, &json!({"result": true})))
}

#[tokio::test(flavor = "multi_thread")]
async fn under_an_authorization_plugin_a_login_needs_no_policy_of_its_own() {
    let identities = Identities::start();
    let plugin = allowing_plugin();
    let mut lines = identities.lines();
    lines.push(format!("policy_plugin url={}", plugin.base()));
    let server = TestServer::start_configured("sts-roles-plugin", &lines).await;
    let corp_arn = role_arn(&server, "corp").await;
    let role_token = identities.idp.token(claims(&identities.idp, ROLE_CLIENT_ID, json!({})));
    let by_role = web_identity(&server, &role_token, &format!("&RoleArn={corp_arn}")).await;
    assert_eq!(by_role.status, 200, "{}", by_role.text());
    let ghost_arn = role_arn(&server, "ghost").await;
    let ghost_token = identities.idp.token(claims(&identities.idp, GHOST_CLIENT_ID, json!({})));
    let undefined = web_identity(&server, &ghost_token, &format!("&RoleArn={ghost_arn}")).await;
    assert_eq!(undefined.status, 200, "the plugin decides on the policy the role names: {}", undefined.text());
    let by_ldap = ldap_login(&server).await;
    assert_eq!(by_ldap.status, 200, "a user without a policy logs in, the plugin decides what it may do: {}", by_ldap.text());
    let no_policy = web_identity(&server, &identities.claim_token("nosuchpolicy"), "").await;
    assert_eq!(no_policy.status, 403, "a claim login that names no policy of the server has no role to check: {}", no_policy.text());
}

/// Makes every credential that is signed fail: the server is part of a site replication whose service account is not known.
fn break_signing(server: &TestServer) {
    *site_replication_system(&server.app.repl).enabled.write() = true;
}

fn repair_signing(server: &TestServer) {
    *site_replication_system(&server.app.repl).enabled.write() = false;
}

async fn all_logins(server: &TestServer, token: &str) -> Vec<(&'static str, Reply)> {
    vec![("assume role", assume_role(server).await), ("web identity", web_identity(server, token, "").await), ("ldap", ldap_login(server).await)]
}

#[tokio::test(flavor = "multi_thread")]
async fn credentials_that_cannot_be_signed_or_stored_fail_every_login() {
    let identities = Identities::start();
    let plugin = allowing_plugin();
    let mut lines = identities.lines();
    lines.push(format!("policy_plugin url={}", plugin.base()));
    let server = TestServer::start_configured("sts-credentials", &lines).await;
    let token = identities.claim_token("readwrite");
    break_signing(&server);
    let unauthenticated = assume_role(&server).await;
    assert_eq!(unauthenticated.status, 403, "a server that cannot sign does not know its callers: {}", unauthenticated.text());
    for (what, reply) in [("web identity", web_identity(&server, &token, "").await), ("ldap", ldap_login(&server).await)] {
        assert_eq!((reply.status, error_code(&reply).as_str()), (500, "InternalError"), "signing, {what}: {}", reply.text());
    }
    repair_signing(&server);
    for (what, reply) in all_logins(&server, &token).await {
        assert_eq!(reply.status, 200, "{what}: {}", reply.text());
    }
    lose_two_drives(&server);
    for (what, reply) in all_logins(&server, &token).await {
        assert_eq!((reply.status, error_code(&reply).as_str()), (500, "InternalError"), "storing, {what}: {}", reply.text());
    }
}

fn custom_token_plugin() -> HttpServer {
    HttpServer::start(|_, _| Resp::json(200, &json!({"user": "carol", "maxValiditySeconds": 3600, "claims": {}})))
}

fn custom_token_form(arn: &str) -> String {
    format!("Action=AssumeRoleWithCustomToken&Version=2011-06-15&Token=good&RoleArn={arn}")
}

async fn plugin_role_arn(server: &TestServer) -> String {
    server.app.iam.authn_plugin().expect("the identity plugin is configured").get_role_info().keys().next().expect("one role").string()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_custom_token_role_needs_a_defined_policy_unless_a_plugin_decides_and_its_credentials_can_fail() {
    let plugin = custom_token_plugin();
    let undefined = TestServer::start_configured("sts-custom-undefined", &[format!("identity_plugin url={}/authn role_policy=nosuchpolicy", plugin.base())]).await;
    let arn = plugin_role_arn(&undefined).await;
    let refused = undefined.send_unsigned_sts_query(&custom_token_form(&arn), None).await;
    assert_eq!((refused.status, error_code(&refused).as_str()), (400, "InvalidParameterValue"), "{}", refused.text());
    assert!(error_message(&refused).contains("None of the given policies (`nosuchpolicy`) are defined"), "{}", refused.text());
    // a form of the body names another action than the query does
    let other_action = undefined.send_sts(undefined.call("POST", &format!("/?{}", custom_token_form(&arn))).body("Action=AssumeRoleWithWebIdentity").for_service("sts", FORM)).await;
    assert!(error_message(&other_action).contains("Unsupported action AssumeRoleWithWebIdentity"), "{}", other_action.text());

    let decided = allowing_plugin();
    let server = TestServer::start_configured("sts-custom-decided", &[format!("identity_plugin url={}/authn role_policy=nosuchpolicy", plugin.base()), format!("policy_plugin url={}", decided.base())]).await;
    let arn = plugin_role_arn(&server).await;
    break_signing(&server);
    let unsigned = server.send_unsigned_sts_query(&custom_token_form(&arn), None).await;
    assert_eq!((unsigned.status, error_code(&unsigned).as_str()), (500, "InternalError"), "{}", unsigned.text());
    repair_signing(&server);
    let accepted = server.send_unsigned_sts_query(&custom_token_form(&arn), None).await;
    assert_eq!(accepted.status, 200, "{}", accepted.text());
    lose_two_drives(&server);
    let unstored = server.send_unsigned_sts_query(&custom_token_form(&arn), None).await;
    assert_eq!((unstored.status, error_code(&unstored).as_str()), (500, "InternalError"), "{}", unstored.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_certificate_login_needs_the_iam_and_its_credentials_can_fail() {
    let server = TestServer::start("sts-certificate-fails").await;
    let policy = server.put("/api/v1/policies/client-user", super::identity_world::READ_POLICY).await;
    assert_eq!(policy.status, 200, "{}", policy.text());
    {
        let mut config = server.app.iam.iam_sys.sts_tls_config().write();
        config.enabled = true;
        config.insecure_skip_verify = true;
    }
    let form = "Action=AssumeRoleWithCertificate&Version=2011-06-15";
    let login = || server.send_unsigned_sts_query(form, Some(vec![tls::client_certificate("client")]));
    break_signing(&server);
    let unsigned = login().await;
    assert_eq!((unsigned.status, error_code(&unsigned).as_str()), (500, "InternalError"), "{}", unsigned.text());
    repair_signing(&server);
    assert_eq!(login().await.status, 200);
    lose_two_drives(&server);
    let unstored = login().await;
    assert_eq!((unstored.status, error_code(&unstored).as_str()), (500, "InternalError"), "{}", unstored.text());
    let saved = iam_system(&server.app.iam).store.write().take();
    let not_started = login().await;
    assert_eq!((not_started.status, error_code(&not_started).as_str()), (503, "STSIAMNotInitialized"), "{}", not_started.text());
    *iam_system(&server.app.iam).store.write() = saved;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_login_whose_policy_documents_or_expiry_cannot_be_used_fails_with_an_internal_error() {
    let identities = Identities::start();
    let server = TestServer::start_configured("sts-unusable", &identities.lines()).await;
    plant_unreadable_document(&server, "policies/ghostpolicy/policy.json");
    plant_unreadable_document(&server, "policies/brokenpolicy/policy.json");
    let unreadable_claim = web_identity(&server, &identities.claim_token("ghostpolicy"), "").await;
    assert_eq!((unreadable_claim.status, error_code(&unreadable_claim).as_str()), (500, "InternalError"), "{}", unreadable_claim.text());
    assert!(error_message(&unreadable_claim).contains("ghostpolicy"), "{}", unreadable_claim.text());
    let broken_arn = role_arn(&server, "broken").await;
    let broken_token = identities.idp.token(claims(&identities.idp, BROKEN_CLIENT_ID, json!({})));
    let unreadable_role = web_identity(&server, &broken_token, &format!("&RoleArn={broken_arn}")).await;
    assert_eq!((unreadable_role.status, error_code(&unreadable_role).as_str()), (500, "InternalError"), "{}", unreadable_role.text());
    assert!(error_message(&unreadable_role).contains("brokenpolicy"), "{}", unreadable_role.text());
    // a token that never expires in any calendar the server knows
    let endless = identities.idp.token(claims(&identities.idp, CLIENT_ID, json!({"policy": "readwrite", "exp": 9_000_000_000_000_000_i64})));
    let beyond_the_calendar = web_identity(&server, &endless, "").await;
    assert_eq!((beyond_the_calendar.status, error_code(&beyond_the_calendar).as_str()), (500, "InternalError"), "{}", beyond_the_calendar.text());
    assert!(error_message(&beyond_the_calendar).contains("invalid token expiry"), "{}", beyond_the_calendar.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ldap_login_is_refused_for_a_session_policy_a_duration_or_a_policy_mapping_that_cannot_be_used() {
    let identities = Identities::start();
    let plugin = allowing_plugin();
    let mut lines = identities.lines();
    lines.push(format!("policy_plugin url={}", plugin.base()));
    let server = TestServer::start_configured("sts-ldap-unusable", &lines).await;
    let form = "Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15&LDAPUsername=alice&LDAPPassword=alicepw";
    let bad_policy = server.send_unsigned_sts(&format!("{form}&Policy=%7Bnot-json")).await;
    assert_eq!((bad_policy.status, error_code(&bad_policy).as_str()), (400, "InvalidParameterValue"), "{}", bad_policy.text());
    let bad_duration = server.send_unsigned_sts(&format!("{form}&DurationSeconds=5")).await;
    assert_eq!((bad_duration.status, error_code(&bad_duration).as_str()), (400, "InvalidParameterValue"), "{}", bad_duration.text());
    plant_unreadable_document(&server, "policydb/sts-users/uid=alice,ou=people,dc=example,dc=org.json");
    let unreadable_mapping = server.send_unsigned_sts(form).await;
    assert_eq!((unreadable_mapping.status, error_code(&unreadable_mapping).as_str()), (500, "InternalError"), "{}", unreadable_mapping.text());
}

async fn assume_role_as(server: &TestServer, who: &Who, form: String) -> Reply {
    server.send_sts(server.call("POST", "/").body(form).with_session_token(&who.access_key, &who.secret_key, &who.session_token).for_service("sts", FORM)).await
}

#[tokio::test(flavor = "multi_thread")]
async fn an_assume_role_call_is_refused_for_a_body_a_form_or_a_user_that_cannot_be_read() {
    let server = start_with_users("sts-assume-unusable").await;
    let (root, alice, bob) = (Who::root(), Who::user("alice"), Who::user("bob"));
    let too_large = assume_role_as(&server, &root, "x".repeat((10 << 20) + 1)).await;
    assert_eq!((too_large.status, error_code(&too_large).as_str()), (400, "InvalidParameterValue"), "{}", error_message(&too_large));
    let malformed = assume_role_as(&server, &root, "Action=AssumeRole&Version=2011-06-15&bad=%zz".to_string()).await;
    assert_eq!((malformed.status, error_code(&malformed).as_str()), (400, "InvalidParameterValue"), "{}", malformed.text());
    let form = "Action=AssumeRole&Version=2011-06-15".to_string();
    plant_unreadable_document(&server, "policydb/users/bob.json");
    let unreadable_mapping = assume_role_as(&server, &bob, form.clone()).await;
    assert_eq!((unreadable_mapping.status, error_code(&unreadable_mapping).as_str()), (400, "InvalidParameterValue"), "{}", unreadable_mapping.text());
    plant_unreadable_document(&server, "users/alice/identity.json");
    let unreadable_revision = assume_role_as(&server, &alice, form).await;
    assert_eq!((unreadable_revision.status, error_code(&unreadable_revision).as_str()), (500, "InternalError"), "{}", unreadable_revision.text());
}
