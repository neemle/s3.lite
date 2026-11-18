//! The LDAP identity provider against an in-process LDAP server: the policy mappings of LDAP users and groups, the login of
//! an LDAP user (STS), its temporary credentials, and the service accounts and access key lists of LDAP users.
use super::server::{Reply, TestServer};
use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use s3lite_testkit::ldap_server::standard_directory::{self, ALICE, BOB, GROUPS, PEOPLE, SVC_DN, SVC_PW};

const GROUP_FILTER: &str = "(&(objectClass=groupOfNames)(member=%d))";

/// The config line that points the LDAP identity at the directory server.
fn identity_line(directory: &LdapServer) -> String {
    format!(
        "identity_ldap server_addr={} server_insecure=on lookup_bind_dn=\"{SVC_DN}\" lookup_bind_password={SVC_PW} \
         user_dn_search_base_dn=\"{PEOPLE}\" user_dn_search_filter=\"(uid=%s)\" group_search_base_dn=\"{GROUPS}\" group_search_filter=\"{GROUP_FILTER}\"",
        directory.addr()
    )
}

/// A server with the LDAP identity on a directory with five people and three groups; the directory stays up with the server.
async fn start(tag: &str) -> (TestServer, LdapServer) {
    let directory = LdapServer::dir(standard_directory::standard());
    let server = TestServer::start_configured(tag, &[identity_line(&directory)]).await;
    (server, directory)
}

fn element(body: &str, name: &str) -> String {
    let open = format!("<{name}>");
    let start = body.find(&open).unwrap_or_else(|| panic!("no <{name}> in {body}")) + open.len();
    let end = body[start..].find('<').unwrap() + start;
    body[start..end].to_string()
}

/// The three parts of the credentials in an STS answer.
struct Login {
    access_key: String,
    secret_key: String,
    session_token: String,
}

async fn ldap_login(server: &TestServer, username: &str, password: &str) -> Reply {
    server.send_unsigned_sts(&format!("Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15&LDAPUsername={username}&LDAPPassword={password}")).await
}

fn error_code(reply: &Reply) -> String {
    reply.text().split("<Code>").nth(1).and_then(|rest| rest.split("</Code>").next()).unwrap_or_default().to_string()
}

fn login_of(reply: &Reply) -> Login {
    assert_eq!(reply.status, 200, "{}", reply.text());
    let body = reply.text();
    Login { access_key: element(&body, "AccessKeyId"), secret_key: element(&body, "SecretAccessKey"), session_token: element(&body, "SessionToken") }
}

async fn attach(server: &TestServer, policy: &str, target: &str) -> Reply {
    server.post("/api/v1/ldap/policy-mappings/attach", format!(r#"{{"policies":["{policy}"],{target}}}"#)).await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_ldap_identity_is_enabled_by_the_server_config() {
    let (server, directory) = start("ldap-config").await;
    let listed = server.get("/api/v1/identity-providers/ldap").await;
    assert_eq!(listed.status, 200, "{}", listed.text());
    assert_eq!(listed.json(), serde_json::json!([{"type": "ldap", "name": "_", "enabled": true}]));
    let info = server.get("/api/v1/identity-providers/ldap/_").await;
    assert_eq!(info.status, 200, "{}", info.text());
    assert!(info.text().contains(&directory.addr()), "{}", info.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_with_a_policy_logs_in_and_works_with_its_credentials() {
    let (server, _directory) = start("ldap-login").await;
    let mapped = attach(&server, "readwrite", &format!(r#""user":"{ALICE}""#)).await;
    assert_eq!(mapped.status, 200, "{}", mapped.text());
    assert_eq!(mapped.json()["policiesAttached"], serde_json::json!(["readwrite"]), "{}", mapped.text());

    let login = login_of(&ldap_login(&server, "alice", "alicepw").await);
    let own = server.send(server.call("GET", &format!("/api/v1/ldap/access-keys?userDN={ALICE}&listType=sts-only")).with_session_token(&login.access_key, &login.secret_key, &login.session_token)).await;
    assert_eq!(own.status, 200, "{}", own.text());
    let keys = own.json();
    assert_eq!(keys["stsKeys"][0]["accessKey"], login.access_key, "{keys}");
    assert!(keys["serviceAccounts"].as_array().is_none_or(Vec::is_empty), "{keys}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_login_that_the_directory_or_the_policies_refuse_is_answered_with_its_reason() {
    let (server, _directory) = start("ldap-refused").await;
    let wrong_password = ldap_login(&server, "alice", "wrong").await;
    assert_eq!((wrong_password.status, error_code(&wrong_password).as_str()), (400, "InvalidParameterValue"), "{}", wrong_password.text());
    assert!(wrong_password.text().contains("user not found or invalid password"), "{}", wrong_password.text());
    let unknown_user = ldap_login(&server, "nobody", "whatever").await;
    assert_eq!(unknown_user.status, 400, "{}", unknown_user.text());
    let no_policy = ldap_login(&server, "alice", "alicepw").await;
    assert_eq!(no_policy.status, 400, "{}", no_policy.text());
    assert!(no_policy.text().contains("expecting a policy to be set"), "{}", no_policy.text());
    let bad_duration = server.send_unsigned_sts("Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15&LDAPUsername=alice&LDAPPassword=alicepw&DurationSeconds=1").await;
    assert_eq!(bad_duration.status, 400, "{}", bad_duration.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn policies_attach_to_groups_and_the_mappings_list_by_user_group_or_policy() {
    let (server, _directory) = start("ldap-mappings").await;
    let group = format!("cn=devs,{GROUPS}");
    assert_eq!(attach(&server, "readonly", &format!(r#""group":"{group}""#)).await.status, 200);
    assert_eq!(attach(&server, "readwrite", &format!(r#""user":"{BOB}""#)).await.status, 200);

    let all = server.get("/api/v1/ldap/policy-mappings").await;
    assert_eq!(all.status, 200, "{}", all.text());
    let by_policy = server.get("/api/v1/ldap/policy-mappings?policy=readonly").await;
    assert_eq!(by_policy.status, 200, "{}", by_policy.text());
    assert!(by_policy.text().contains("devs"), "{}", by_policy.text());
    let by_user = server.get(&format!("/api/v1/ldap/policy-mappings?user={BOB}")).await;
    assert!(by_user.text().contains("readwrite"), "{}", by_user.text());
    // a login of a member of the group is let in by the group policy alone
    let login = login_of(&ldap_login(&server, "alice", "alicepw").await);
    assert!(!login.access_key.is_empty());

    let detached = server.post("/api/v1/ldap/policy-mappings/detach", format!(r#"{{"policies":["readwrite"],"user":"{BOB}"}}"#)).await;
    assert_eq!(detached.status, 200, "{}", detached.text());
    let refused = [
        ("/api/v1/ldap/policy-mappings/swap", format!(r#"{{"policies":["readwrite"],"user":"{BOB}"}}"#)),
        ("/api/v1/ldap/policy-mappings/attach", "not json".to_string()),
        ("/api/v1/ldap/policy-mappings/attach", r#"{"policies":[]}"#.to_string()),
        ("/api/v1/ldap/policy-mappings/attach", format!(r#"{{"policies":["nosuchpolicy"],"user":"{BOB}"}}"#)),
        ("/api/v1/ldap/policy-mappings/attach", r#"{"policies":["readonly"],"user":"uid=nobody,ou=people,dc=example,dc=org"}"#.to_string()),
    ];
    for (path, body) in refused {
        let reply = server.post(path, body.clone()).await;
        assert_eq!(reply.status / 100, 4, "{path} {body}: {}", reply.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_account_of_an_ldap_user_is_made_for_the_caller_or_by_the_administrator() {
    let (server, _directory) = start("ldap-service").await;
    assert_eq!(attach(&server, "readwrite", &format!(r#""user":"{ALICE}""#)).await.status, 200);
    let login = login_of(&ldap_login(&server, "alice", "alicepw").await);

    // the administrator names the login name of the user, not the DN
    let by_root = server.put("/api/v1/ldap/service-accounts", r#"{"targetUser":"alice","accessKey":"aliceservice1","secretKey":"aliceservice-secret1"}"#).await;
    assert_eq!(by_root.status, 200, "{}", by_root.text());
    let dn_refused = server.put("/api/v1/ldap/service-accounts", format!(r#"{{"targetUser":"{ALICE}","accessKey":"aliceservice2","secretKey":"aliceservice-secret2"}}"#)).await;
    assert_eq!(dn_refused.status, 400, "{}", dn_refused.text());
    assert!(dn_refused.text().contains("Expected LDAP short username"), "{}", dn_refused.text());
    let unknown = server.put("/api/v1/ldap/service-accounts", r#"{"targetUser":"nobody","accessKey":"nobodyservice","secretKey":"nobodyservice-secret"}"#).await;
    assert_eq!(unknown.status, 404, "{}", unknown.text());
    let no_policy = server.put("/api/v1/ldap/service-accounts", r#"{"targetUser":"bob","accessKey":"bobservice1","secretKey":"bobservice-secret1"}"#).await;
    assert_eq!(no_policy.status, 404, "{}", no_policy.text());
    assert!(no_policy.text().contains("No policy set"), "{}", no_policy.text());

    // the caller makes its own
    let own = server
        .send(server.call("PUT", "/api/v1/ldap/service-accounts").body(r#"{"accessKey":"alicemine1","secretKey":"alicemine-secret1"}"#).with_session_token(&login.access_key, &login.secret_key, &login.session_token))
        .await;
    assert_eq!(own.status, 200, "{}", own.text());

    let listed = server.get(&format!("/api/v1/ldap/access-keys?userDN={ALICE}&listType=svcacc-only")).await;
    assert_eq!(listed.status, 200, "{}", listed.text());
    let accounts: Vec<String> = listed.json()["serviceAccounts"].as_array().unwrap().iter().map(|account| account["accessKey"].as_str().unwrap().to_string()).collect();
    assert!(accounts.contains(&"aliceservice1".to_string()) && accounts.contains(&"alicemine1".to_string()), "{accounts:?}");
    let missing = server.get("/api/v1/ldap/access-keys?userDN=uid=nobody,ou=people,dc=example,dc=org").await;
    assert_eq!(missing.status / 100, 4, "{}", missing.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bulk_listing_of_access_keys_covers_all_users_or_the_named_ones() {
    let (server, _directory) = start("ldap-bulk").await;
    assert_eq!(attach(&server, "readwrite", &format!(r#""user":"{ALICE}""#)).await.status, 200);
    let login = login_of(&ldap_login(&server, "alice", "alicepw").await);
    let all = server.get("/api/v1/ldap/access-keys?listType=all&all=true").await;
    assert_eq!(all.status, 200, "{}", all.text());
    assert!(all.json().as_object().unwrap().values().any(|keys| keys["stsKeys"][0]["accessKey"] == login.access_key), "{}", all.text());
    let sts_only = server.get(&format!("/api/v1/ldap/access-keys?listType=sts-only&userDNs={ALICE}&userDNs={BOB}")).await;
    assert_eq!(sts_only.status, 200, "{}", sts_only.text());
    let service_only = server.get("/api/v1/ldap/access-keys?listType=svcacc-only&all=true").await;
    assert_eq!(service_only.status, 200, "{}", service_only.text());
    assert_eq!(service_only.json(), serde_json::json!({}));
    for query in ["listType=nonsense&all=true", &format!("listType=all&all=true&userDNs={ALICE}")] {
        let refused = server.get(&format!("/api/v1/ldap/access-keys?{query}")).await;
        assert_eq!(refused.status, 400, "{query}: {}", refused.text());
    }
    // the caller alone, with its own credentials
    let own = server.send(server.call("GET", "/api/v1/ldap/access-keys?listType=all").with_session_token(&login.access_key, &login.secret_key, &login.session_token)).await;
    assert_eq!(own.status, 200, "{}", own.text());
    let other = server.send(server.call("GET", &format!("/api/v1/ldap/access-keys?listType=all&userDNs={BOB}")).with_session_token(&login.access_key, &login.secret_key, &login.session_token)).await;
    assert_eq!(other.status, 403, "{}", other.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_login_with_the_parameters_in_the_query_is_answered_like_the_form_post() {
    let (server, _directory) = start("ldap-query").await;
    assert_eq!(attach(&server, "readwrite", &format!(r#""user":"{ALICE}""#)).await.status, 200);
    let reply = server.send_unsigned_sts_query("Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15&LDAPUsername=alice&LDAPPassword=alicepw", None).await;
    assert_eq!(login_of(&reply).access_key.len(), 20);
}
