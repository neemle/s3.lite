//! A server with the LDAP identity on an in-process directory: logins, policy mappings, service accounts and key lists.
use crate::support::{Admin, Call, Keys, Reply, element, keys_of_login};
use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use s3lite_testkit::ldap_server::standard_directory::{self, ALICE, BOB, GROUPS, PEOPLE, SVC_DN, SVC_PW};
use s3lite_types::reloc::misc::must_get_uuid;
use serde_json::{Value, json};
use std::sync::LazyLock;

/// The password of Alice in the directory of this run, generated so that none is written in the source.
static ALICE_PASSWORD: LazyLock<String> = LazyLock::new(must_get_uuid);

/// The config line that points the LDAP identity at the directory server.
fn identity_line(directory: &LdapServer) -> String {
    format!(
        "identity_ldap server_addr={} server_insecure=on lookup_bind_dn=\"{SVC_DN}\" lookup_bind_password={SVC_PW} \
         user_dn_search_base_dn=\"{PEOPLE}\" user_dn_search_filter=\"(uid=%s)\" group_search_base_dn=\"{GROUPS}\" \
         group_search_filter=\"(&(objectClass=groupOfNames)(member=%d))\"",
        directory.addr()
    )
}

/// The server and its directory, which stays up with it.
async fn start(tag: &str) -> (Admin, LdapServer) {
    let directory = LdapServer::dir(standard_directory::standard().user(ALICE, &ALICE_PASSWORD));
    let admin = Admin::start_configured(tag, &[identity_line(&directory)]).await;
    (admin, directory)
}

async fn login(admin: &Admin, user: &str, password: &str) -> Reply {
    let form =
        format!("Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15&LDAPUsername={user}&LDAPPassword={password}");
    admin.sts(&form).await
}

async fn mapping(admin: &Admin, operation: &str, body: &Value) -> Reply {
    let path = format!("/ldap/policy-mappings/{operation}");
    admin.send(Call::admin("POST", &path).json(body)).await
}

/// Alice with the readwrite policy, logged in.
async fn alice_logged_in(tag: &str) -> (Admin, LdapServer, Keys) {
    let (admin, directory) = start(tag).await;
    mapping(&admin, "attach", &json!({"policies": ["readwrite"], "user": ALICE}))
        .await
        .done();
    let keys = keys_of_login(&login(&admin, "alice", &ALICE_PASSWORD).await.done());
    (admin, directory, keys)
}

fn create(body: &Value) -> Call<'static> {
    Call::admin("PUT", "/ldap/service-accounts").json(body)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_with_a_policy_logs_in_and_lists_its_own_keys() {
    let (admin, _directory, keys) = alice_logged_in("ldap-login").await;
    let call = Call::admin("GET", "/ldap/access-keys")
        .query("userDN", ALICE)
        .query("listType", "sts-only");
    let own = admin.send_as(&keys, call).await.done().json();
    assert_eq!(own["stsKeys"][0]["accessKey"], keys.access.as_str(), "{own}");
}

#[tokio::test(flavor = "multi_thread")]
async fn logins_that_the_directory_or_the_policies_refuse_say_why() {
    let (admin, _directory) = start("ldap-refused").await;
    for (user, password) in [
        ("alice", must_get_uuid()),
        ("nobody", must_get_uuid()),
        ("alice", ALICE_PASSWORD.clone()),
        ("", String::new()),
    ] {
        let reply = login(&admin, user, &password).await;
        assert!(reply.status >= 400, "{user}: {}", reply.text());
        assert!(!element(&reply.text(), "Code").is_empty());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mappings_are_listed_by_user_group_and_policy() {
    let (admin, _directory) = start("ldap-mappings").await;
    let group = format!("cn=devs,{GROUPS}");
    mapping(&admin, "attach", &json!({"policies": ["readonly"], "group": group}))
        .await
        .done();
    mapping(&admin, "attach", &json!({"policies": ["readwrite"], "user": BOB}))
        .await
        .done();
    let list = |key: &'static str, value: &'static str| Call::admin("GET", "/ldap/policy-mappings").query(key, value);
    let by_policy = admin.send(list("policy", "readonly")).await.done().text();
    assert!(by_policy.contains("devs"), "{by_policy}");
    let by_user = admin.send(list("user", BOB)).await.done().text();
    assert!(by_user.contains("readwrite"), "{by_user}");
    admin.get("/ldap/policy-mappings").await.done();
    mapping(&admin, "detach", &json!({"policies": ["readwrite"], "user": BOB}))
        .await
        .done();
}

#[tokio::test(flavor = "multi_thread")]
async fn mappings_that_can_not_be_applied_are_refused() {
    let (admin, _directory) = start("ldap-mappings-bad").await;
    let stranger = "uid=nobody,ou=people,dc=example,dc=org";
    for (operation, body) in [
        ("swap", json!({"policies": ["readwrite"], "user": BOB})),
        ("attach", json!({"policies": []})),
        ("attach", json!({"policies": ["nosuchpolicy"], "user": BOB})),
        ("attach", json!({"policies": ["readonly"], "user": stranger})),
        (
            "attach",
            json!({"policies": ["readonly"], "group": "cn=none,dc=example,dc=org"}),
        ),
    ] {
        let reply = mapping(&admin, operation, &body).await;
        assert!(reply.status >= 400, "{operation} {body}: {}", reply.text());
    }
    let broken = Call::admin("POST", "/ldap/policy-mappings/attach").body("not json");
    assert!(admin.send(broken).await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn service_accounts_of_ldap_users_are_made_by_the_user_or_the_administrator() {
    let (admin, _directory, keys) = alice_logged_in("ldap-service").await;
    let secret = "service-secret-key-1";
    let body = json!({"targetUser": "alice", "accessKey": "aliceservice1", "secretKey": secret});
    admin.send(create(&body)).await.done();
    let own = json!({"accessKey": "alicemine1", "secretKey": secret});
    admin.send_as(&keys, create(&own)).await.done();
    let call = Call::admin("GET", "/ldap/access-keys")
        .query("userDN", ALICE)
        .query("listType", "svcacc-only");
    let listed = admin.send(call).await.done().text();
    assert!(
        listed.contains("aliceservice1") && listed.contains("alicemine1"),
        "{listed}"
    );
    for target in [ALICE, "nobody", "bob"] {
        let body = json!({"targetUser": target, "accessKey": "otherservice1", "secretKey": secret});
        let reply = admin.send(create(&body)).await;
        assert!(reply.status >= 400, "{target}: {}", reply.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bulk_listing_covers_all_users_the_named_ones_or_the_caller() {
    let (admin, _directory, keys) = alice_logged_in("ldap-bulk").await;
    let kind = |value: &'static str| Call::admin("GET", "/ldap/access-keys").query("listType", value);
    let every = admin.send(kind("all").query("all", "true")).await.done().text();
    assert!(every.contains(&keys.access), "{every}");
    admin
        .send(kind("sts-only").query("userDNs", ALICE).query("userDNs", BOB))
        .await
        .done();
    admin.send(kind("svcacc-only").query("all", "true")).await.done();
    admin.send_as(&keys, kind("all")).await.done();
    admin
        .send_as(&keys, kind("all").query("userDNs", BOB))
        .await
        .refused(403);
    admin.send(kind("nonsense").query("all", "true")).await.refused(400);
    admin
        .send(kind("all").query("all", "true").query("userDNs", ALICE))
        .await
        .refused(400);
    let stranger = Call::admin("GET", "/ldap/access-keys").query("userDN", "uid=nobody,ou=people,dc=example,dc=org");
    assert!(admin.send(stranger).await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_internal_users_and_groups_are_left_to_the_directory() {
    let (admin, _directory) = start("ldap-internal").await;
    let user = json!({"secretKey": "zed-secret-key-1", "status": "enabled"});
    admin
        .send(Call::admin("PUT", "/users/zed").json(&user))
        .await
        .refused(403);
    let members = json!({"group": "devs", "members": ["alice"]});
    admin
        .send(Call::admin("PUT", "/groups/devs/members").json(&members))
        .await
        .refused(403);
    let map = |name: &'static str, is_group: &'static str| {
        let call = Call::admin("PUT", "/policy-mappings").query("policyName", "readwrite");
        call.query("userOrGroup", name).query("isGroup", is_group)
    };
    admin.send(map("alice", "false")).await.done();
    let users = admin.get("/users").await.done().json();
    assert_eq!(users[ALICE]["policyName"], "readwrite", "{users}");
    for (name, is_group) in [("nobody", "false"), ("rootaccesskey", "false"), ("devs", "true")] {
        let reply = admin.send(map(name, is_group)).await;
        assert!(reply.status >= 400, "{name}: {}", reply.text());
    }
    let attach = json!({"policies": ["readwrite"], "user": "nobody"});
    let wrong = admin
        .send(Call::admin("POST", "/policy-mappings/attach").json(&attach))
        .await;
    assert!(wrong.status >= 400 && wrong.text().contains("LDAP"), "{}", wrong.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_export_of_an_ldap_server_is_imported_again() {
    let (admin, _directory, keys) = alice_logged_in("ldap-transfer").await;
    let body = json!({"accessKey": "alicemine1", "secretKey": "service-secret-key-1"});
    admin.send_as(&keys, create(&body)).await.done();
    mapping(
        &admin,
        "attach",
        &json!({"policies": ["readonly"], "group": format!("cn=devs,{GROUPS}")}),
    )
    .await
    .done();
    let zip = admin.get("/iam/export").await.done().body;
    let result = admin
        .send(Call::admin("PUT", "/iam/import").body(zip))
        .await
        .done()
        .text();
    assert!(result.contains("alicemine1"), "{result}");
}
