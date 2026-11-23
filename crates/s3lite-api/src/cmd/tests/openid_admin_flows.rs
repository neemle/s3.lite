//! The access keys of OpenID users in the admin API: who lists which keys, which keys belong to a config of the provider, and
//! what a login leaves for the revocation of its tokens.
use crate::cmd::admin_handlers_users::{ALL_SVC_ACCTS_FILE, IAM_ASSETS_DIR};
use crate::cmd::peer_rest_server::reply;
use crate::cmd::rest_kit::trace::named;
use crate::cmd::tests::identity_world::{
    FORM, Who, assume_role, element, iam_without_documents, send_as, service_account,
    start_with_users,
};
use s3lite_config::internal::config;
use s3lite_kernel::domain::kernel::arn;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{AuthCtx, AuthPorts, PoolDecommissionControl, SrDepsPorts, account, new_iam_sys_with};
use s3lite_types::cmd::EndpointsListExt;
use s3lite_types::cmd::endpoint::url;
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
use super::server::TestServer;
use crate::cmd::rest_kit::ZipBuf;
use s3lite_testkit::oidc_provider::Idp;
use s3lite_time::Timestamp;
use serde_json::json;

const CLIENT_ID: &str = "claim-client";
const ROLE_CLIENT_ID: &str = "role-client";

fn identity_lines(idp: &Idp) -> Vec<String> {
    let url = idp.config_url();
    vec![
        format!("identity_openid config_url={url} client_id={CLIENT_ID} client_secret=secret claim_name=policy user_id_claim=sub user_readable_claim=email"),
        format!("identity_openid:corp config_url={url} client_id={ROLE_CLIENT_ID} client_secret=secret role_policy=readwrite"),
    ]
}

fn claims(idp: &Idp, client_id: &str, subject: &str, extra: serde_json::Value) -> serde_json::Value {
    let mut claims = json!({"sub": subject, "iss": idp.srv.base(), "aud": client_id, "exp": chrono::Utc::now().timestamp() + 3600, "email": format!("{subject}@example.org")});
    claims.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    claims
}

/// The credentials of a web identity login of the subject with the policy readwrite by a claim.
async fn login(server: &TestServer, idp: &Idp, subject: &str) -> Who {
    let token = idp.token(claims(idp, CLIENT_ID, subject, json!({"policy": "readwrite"})));
    let reply = server.send_unsigned_sts(&format!("Action=AssumeRoleWithWebIdentity&Version=2011-06-15&WebIdentityToken={token}")).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let body = reply.text();
    Who { access_key: element(&body, "AccessKeyId"), secret_key: element(&body, "SecretAccessKey"), session_token: element(&body, "SessionToken") }
}

async fn role_login(server: &TestServer, idp: &Idp, subject: &str) -> Who {
    let listed = server.get("/api/v1/identity-providers/openid").await.json();
    let arn = listed.as_array().unwrap().iter().find(|item| item["name"] == "corp").unwrap()["roleARN"].as_str().unwrap().to_string();
    let token = idp.token(claims(idp, ROLE_CLIENT_ID, subject, json!({})));
    let reply = server.send_unsigned_sts(&format!("Action=AssumeRoleWithWebIdentity&Version=2011-06-15&WebIdentityToken={token}&RoleArn={arn}")).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let body = reply.text();
    Who { access_key: element(&body, "AccessKeyId"), secret_key: element(&body, "SecretAccessKey"), session_token: element(&body, "SessionToken") }
}

/// The users of the config in the reply of the listing, as (ID of the user, number of STS keys, number of service accounts).
fn users_of(listing: &serde_json::Value, config: &str) -> Vec<(String, usize, usize)> {
    let config = listing.as_array().unwrap().iter().find(|item| item["configName"] == config).unwrap_or_else(|| panic!("no config {config} in {listing}"));
    let count = |user: &serde_json::Value, keys: &str| user[keys].as_array().map_or(0, Vec::len);
    let mut users: Vec<(String, usize, usize)> = config["users"].as_array().unwrap().iter().map(|user| (user["ID"].as_str().unwrap().to_string(), count(user, "stsKeys"), count(user, "serviceAccounts"))).collect();
    users.sort();
    users
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_whose_openid_config_is_not_loaded_says_that_openid_is_not_enabled() {
    let server = TestServer::start("openid-admin-off").await;
    let listed = server.get("/api/v1/openid/access-keys?listType=all&all=true&allConfigs=true").await;
    assert_eq!((listed.status, listed.text().as_str()), (200, r#"[{"configName":"_","users":[]}]"#), "a server without provider has the default config and no user");
    *server.app.iam.iam_sys.write() = Some(std::sync::Arc::new(new_iam_sys_with(AuthCtx::of(server.app))));
    let reply = server.get("/api/v1/openid/access-keys?listType=all&all=true&allConfigs=true").await;
    assert_eq!(reply.status, 400, "{}", reply.text());
    assert!(reply.text().contains("OpenID"), "{}", reply.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_openid_user_lists_the_own_keys_and_an_administrator_those_of_every_user() {
    let idp = Idp::start();
    let server = TestServer::start_configured("openid-admin-keys", &identity_lines(&idp)).await;
    let first = login(&server, &idp, "user-1").await;
    let second = login(&server, &idp, "user-2").await;
    let account = service_account(&server, &first, json!({})).await;
    let by_role = role_login(&server, &idp, "user-3").await;
    let _ = account;
    let role_account = send_as(&server, &by_role, "GET", "/api/v1/account", "").await.json();
    assert_eq!(role_account["Policy"]["Statement"][0]["Action"], json!(["s3:*"]), "the policy that the role maps to: {role_account}");

    let all = server.get("/api/v1/openid/access-keys?listType=all&allConfigs=true&all=true").await.json();
    assert_eq!(users_of(&all, "_"), [("user-1".to_string(), 1, 1), ("user-2".to_string(), 1, 0)], "{all}");
    assert_eq!(users_of(&all, "corp"), [("user-3".to_string(), 1, 0)], "{all}");
    let service_only = server.get("/api/v1/openid/access-keys?listType=svcacc-only&allConfigs=true&all=true").await.json();
    assert_eq!(users_of(&service_only, "_"), [("user-1".to_string(), 0, 1)], "{service_only}");
    let named = server.get("/api/v1/openid/access-keys?listType=all&allConfigs=true&users=user-2").await.json();
    assert_eq!(users_of(&named, "_"), [("user-2".to_string(), 1, 0)], "only the named users: {named}");

    // the caller alone, by default or by name; the others only by who may list them
    let parent = server.get("/api/v1/openid/access-keys?listType=all&allConfigs=true&users=user-1").await.json()[0]["users"][0]["minioAccessKey"].as_str().unwrap().to_string();
    for query in ["listType=all&allConfigs=true".to_string(), format!("listType=all&allConfigs=true&users={parent}")] {
        let own = send_as(&server, &first, "GET", &format!("/api/v1/openid/access-keys?{query}"), "").await;
        assert_eq!(own.status, 200, "{query}: {}", own.text());
        assert_eq!(users_of(&own.json(), "_"), [("user-1".to_string(), 1, 1)], "{query}: {}", own.text());
    }
    for query in ["listType=all&allConfigs=true&all=true", "listType=all&allConfigs=true&users=user-2"] {
        let refused = send_as(&server, &second, "GET", &format!("/api/v1/openid/access-keys?{query}"), "").await;
        assert_eq!(refused.status, 403, "{query}: {}", refused.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_that_belongs_to_no_config_of_the_provider_is_not_listed() {
    let idp = Idp::start();
    let server = TestServer::start_configured("openid-admin-foreign", &identity_lines(&idp)).await;
    login(&server, &idp, "user-1").await;
    let alice = assume_role(&server, &Who::root(), None).await;
    let mut zip = ZipBuf::new();
    // a service account that has a subject and neither a role nor a policy claim
    let foreign = r#"{"foreignkey1":{"parent":"someone","accessKey":"foreignkey1","secretKey":"foreignkey1-secret","claims":{"sub":"foreign","sa-policy":"inherited-policy"},"status":"on"}}"#;
    zip.add(&path_join(&[IAM_ASSETS_DIR, ALL_SVC_ACCTS_FILE]), 0o600, Timestamp::now(), foreign.as_bytes()).unwrap();
    let imported = server.put("/api/v1/iam/import", zip.finish().unwrap()).await;
    assert_eq!(imported.json()["added"]["serviceAccounts"], json!(["foreignkey1"]), "{}", imported.text());
    let all = server.get("/api/v1/openid/access-keys?listType=all&allConfigs=true&all=true").await.json();
    assert_eq!(users_of(&all, "_"), [("user-1".to_string(), 1, 0)], "neither the temporary key of the root user nor the foreign account: {all}");
    let _ = alice;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_login_that_names_a_revocation_type_revokes_its_own_tokens_by_it() {
    let server = start_with_users("openid-admin-revoke").await;
    let alice = Who::user("alice");
    let temp = {
        let form = "Action=AssumeRole&Version=2011-06-15&TokenRevokeType=app1";
        let reply = server.send_sts(server.call("POST", "/").body(form).as_user(&alice.access_key, &alice.secret_key).for_service("sts", FORM)).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        let body = reply.text();
        Who { access_key: element(&body, "AccessKeyId"), secret_key: element(&body, "SecretAccessKey"), session_token: element(&body, "SessionToken") }
    };
    let revoked = send_as(&server, &temp, "DELETE", "/api/v1/tokens/builtin", "").await;
    assert_eq!(revoked.status, 200, "{}", revoked.text());
    let after = send_as(&server, &temp, "GET", "/api/v1/account", "").await;
    assert_eq!(after.status, 403, "the revoked credentials do not sign any more: {}", after.text());
    for query in ["fullRevoke=true", "tokenRevokeType=app1"] {
        let own = send_as(&server, &alice, "DELETE", &format!("/api/v1/tokens/builtin?{query}"), "").await;
        assert_eq!(own.status, 200, "{query}: {}", own.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_openid_listing_of_a_node_without_iam_documents_asks_to_try_again() {
    let idp = Idp::start();
    let server = TestServer::start_configured("openid-admin-not-ready", &identity_lines(&idp)).await;
    iam_without_documents(&server);
    let reply = server.get("/api/v1/openid/access-keys?listType=all&allConfigs=true&all=true").await;
    assert_eq!(reply.status, 503, "{}", reply.text());
}
