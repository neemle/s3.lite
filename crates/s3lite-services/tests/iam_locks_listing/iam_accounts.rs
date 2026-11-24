//! Service accounts and temporary (STS) credentials: creation and its refusals, editing, listing, the decisions taken for
//! them, revocation, and what happens to them when their parent goes.
use crate::common::{READ_DATA_POLICY, WRITE_DATA_POLICY, ctx, get_object, policy_of, put_object, text, user_request};
use crate::server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use s3lite_services::cmd::sigv4_verify::check_claims_from_token;
use s3lite_services::cmd::*;
use s3lite_services::internal::auth;
use s3lite_services::pkg::policy;
use s3lite_time::Timestamp;
use std::time::Duration;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

fn user_key(name: &str) -> MappedPolicyKey<'_> {
    MappedPolicyKey { name, user_type: REG_USER, is_group: false }
}

async fn server_with_alice(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    let iam = server.iam();
    iam.set_policy(&ctx(), "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    iam.set_policy(&ctx(), "write-data", policy_of(WRITE_DATA_POLICY)).await.unwrap();
    iam.create_user(&ctx(), "alice", user_request("alice-secret-key")).await.unwrap();
    iam.policy_db_set(&ctx(), user_key("alice"), "read-data").await.unwrap();
    server
}

/// The credentials of an account as the cache of IAM keeps them: with the claims of their session token.
async fn cached(iam: &IAMSys, credentials: &auth::Credentials) -> auth::Credentials {
    iam.check_key(&ctx(), &credentials.access_key).await.unwrap().0.credentials
}

/// The arguments of a request signed by `credentials`: the claims are those of its session token, as the request
/// authentication reads them.
async fn signed_request(server: &TestServer, credentials: &auth::Credentials, mut args: policy::Args) -> policy::Args {
    let credentials = &cached(&server.iam(), credentials).await;
    // a service account never sends its token: the server reads the one it stored
    let token = if credentials.is_service_account() { "" } else { credentials.session_token.as_str() };
    let (claims, outcome) = check_claims_from_token(&AuthCtx::of(server.app), &ctx(), token, credentials);
    assert!(outcome == ERR_NONE, "the session token is accepted");
    args.account_name = credentials.access_key.clone();
    args.claims = claims.expect("claims");
    args
}

fn in_hours(hours: u64) -> Option<Timestamp> {
    Some(Timestamp::now() + Duration::from_secs(hours * 3600))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_is_created_listed_read_and_deleted() {
    let server = server_with_alice("svc-life").await;
    let iam = server.iam();
    let ctx = ctx();

    let (credentials, _) = iam.new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts { name: "backup".into(), description: "nightly".into(), ..Default::default() }).await.unwrap();
    assert_eq!(credentials.parent_user, "alice");
    assert!(!credentials.session_token.is_empty() && cached(&iam, &credentials).await.is_service_account());
    let (shown, session_policy) = iam.get_service_account(&ctx, &credentials.access_key).await.unwrap();
    assert!(shown.secret_key.is_empty() && shown.session_token.is_empty(), "the secrets are hidden");
    assert_eq!((shown.name.as_str(), shown.description.as_str()), ("backup", "nightly"));
    assert!(session_policy.is_none(), "an account without a policy inherits its parent's");
    assert_eq!(iam.list_service_accounts(&ctx, "alice").await.unwrap().len(), 1);
    assert!(iam.list_service_accounts(&ctx, "bob").await.unwrap().is_empty());
    assert!(iam.list_service_accounts(&ctx, "").await.unwrap().is_empty());
    assert_eq!(iam.list_all_access_keys(&ctx).await.unwrap().len(), 1);
    assert_eq!(iam.is_service_account(&credentials.access_key).unwrap(), (true, "alice".to_string()));
    assert!(iam.get_service_account(&ctx, "nobody").await.is_err());

    iam.delete_service_account(&ctx, &credentials.access_key, true).await.unwrap();
    assert!(iam.list_service_accounts(&ctx, "alice").await.unwrap().is_empty());
    iam.delete_service_account(&ctx, &credentials.access_key, true).await.unwrap();
    iam.delete_service_account(&ctx, "alice", true).await.unwrap();
    assert!(iam.get_user(&ctx, "alice").await.1, "deleting a name that is no service account deletes nothing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_request_is_refused_when_it_is_wrong() {
    let server = server_with_alice("svc-refused").await;
    let iam = server.iam();
    let ctx = ctx();
    let opts = |access_key: &str, secret_key: &str| NewServiceAccountOpts { access_key: access_key.into(), secret_key: secret_key.into(), ..Default::default() };

    assert!(iam.new_service_account(&ctx, "", Vec::new(), opts("", "")).await.is_err(), "a parent is needed");
    assert!(text(iam.new_service_account(&ctx, "alice", Vec::new(), opts("svcacct1", "")).await).contains("secret key must be specified"));
    assert!(text(iam.new_service_account(&ctx, "alice", Vec::new(), opts("", "svcacct1-secret")).await).contains("access key must be specified"));
    assert!(text(iam.new_service_account(&ctx, "alice", Vec::new(), opts("alice", "alice-secret-key")).await).contains("not allowed"));
    assert!(text(iam.new_service_account(&ctx, "alice", Vec::new(), opts("site-replicator-0", "replicator-secret")).await).contains("not allowed"));
    let too_large = format!(r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Action":["s3:GetObject"],"Resource":[{}]}}]}}"#, (0..200).map(|index| format!("\"arn:aws:s3:::bucket-with-a-long-name-{index}/*\"")).collect::<Vec<_>>().join(","));
    let large = NewServiceAccountOpts { session_policy: Some(policy_of(&too_large)), ..Default::default() };
    assert!(text(iam.new_service_account(&ctx, "alice", Vec::new(), large).await).contains("should not exceed"));
    let odd_status = NewServiceAccountOpts { status: "dormant".into(), ..Default::default() };
    assert!(iam.new_service_account(&ctx, "alice", Vec::new(), odd_status).await.is_err());
    let early = NewServiceAccountOpts { expiration: Some(Timestamp::now() + Duration::from_secs(60)), ..Default::default() };
    assert!(text(iam.new_service_account(&ctx, "alice", Vec::new(), early).await).contains("invalid service account expiration"));
    let late = NewServiceAccountOpts { expiration: in_hours(24 * 400), ..Default::default() };
    assert!(iam.new_service_account(&ctx, "alice", Vec::new(), late).await.is_err());
    assert!(iam.list_service_accounts(&ctx, "alice").await.unwrap().is_empty(), "nothing was created");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_may_choose_its_keys_status_and_expiry() {
    let server = server_with_alice("svc-choices").await;
    let iam = server.iam();
    let ctx = ctx();
    let opts = NewServiceAccountOpts { access_key: "svcacct1".into(), secret_key: "svcacct1-secret".into(), status: "off".into(), expiration: in_hours(2), ..Default::default() };
    let (credentials, _) = iam.new_service_account(&ctx, "alice", names(&["devs"]), opts).await.unwrap();
    assert_eq!((credentials.access_key.as_str(), credentials.status.as_str()), ("svcacct1", "off"));
    assert!(credentials.expiration.is_after(&Timestamp::now()));
    assert_eq!(credentials.groups, names(&["devs"]));
    assert!(!iam.check_key(&ctx, "svcacct1").await.unwrap().1, "a disabled account does not authenticate");

    let enabled = NewServiceAccountOpts { access_key: "svcacct2".into(), secret_key: "svcacct2-secret".into(), status: "enabled".into(), ..Default::default() };
    assert!(iam.new_service_account(&ctx, "alice", Vec::new(), enabled).await.unwrap().0.is_valid());
    let disabled = NewServiceAccountOpts { access_key: "svcacct3".into(), secret_key: "svcacct3-secret".into(), status: "disabled".into(), ..Default::default() };
    assert!(!iam.new_service_account(&ctx, "alice", Vec::new(), disabled).await.unwrap().0.is_valid());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_inherits_the_policy_of_its_parent_or_narrows_it_with_a_session_policy() {
    let server = server_with_alice("svc-policy").await;
    let iam = server.iam();
    let ctx = ctx();

    let (inheriting, _) = iam.new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts::default()).await.unwrap();
    assert!(iam.is_allowed(signed_request(&server, &inheriting, get_object("", "data", "x")).await).await, "what the parent may do");
    assert!(!iam.is_allowed(signed_request(&server, &inheriting, put_object("", "data", "x")).await).await, "and no more");

    let narrow = policy_of(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::data/public/*"]}]}"#);
    let (narrowed, _) = iam.new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts { session_policy: Some(narrow), ..Default::default() }).await.unwrap();
    assert!(iam.is_allowed(signed_request(&server, &narrowed, get_object("", "data", "public/x")).await).await);
    assert!(!iam.is_allowed(signed_request(&server, &narrowed, get_object("", "data", "private/x")).await).await, "the session policy narrows the parent's");
    let (_, embedded) = iam.get_service_account(&ctx, &narrowed.access_key).await.unwrap();
    assert!(embedded.is_some());

    let wider = policy_of(WRITE_DATA_POLICY);
    let (widened, _) = iam.new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts { session_policy: Some(wider), ..Default::default() }).await.unwrap();
    assert!(!iam.is_allowed(signed_request(&server, &widened, put_object("", "data", "x")).await).await, "a session policy cannot widen the parent's");

    iam.policy_db_set(&ctx, user_key("alice"), "").await.unwrap();
    assert!(!iam.is_allowed(signed_request(&server, &inheriting, get_object("", "data", "x")).await).await, "no policy of the parent, no access");

    let (owned, _) = iam.new_service_account(&ctx, ROOT_ACCESS_KEY, Vec::new(), NewServiceAccountOpts::default()).await.unwrap();
    assert!(iam.is_allowed(signed_request(&server, &owned, put_object("", "anything", "x")).await).await, "the account of the root user may do everything");
    let mut forged = signed_request(&server, &owned, put_object("", "anything", "x")).await;
    forged.claims.remove("parent");
    assert!(!iam.is_allowed(forged).await, "a token without a parent claim is refused");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_is_edited_in_place() {
    let server = server_with_alice("svc-edit").await;
    let iam = server.iam();
    let ctx = ctx();
    let (credentials, _) = iam.new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts { name: "first".into(), ..Default::default() }).await.unwrap();
    let key = credentials.access_key.clone();

    iam.update_service_account(&ctx, &key, UpdateServiceAccountOpts { name: "second".into(), description: "edited".into(), ..Default::default() }).await.unwrap();
    let (shown, _) = iam.get_service_account(&ctx, &key).await.unwrap();
    assert_eq!((shown.name.as_str(), shown.description.as_str()), ("second", "edited"));

    iam.update_service_account(&ctx, &key, UpdateServiceAccountOpts { secret_key: "a-new-secret-key".into(), expiration: in_hours(3), status: "off".into(), ..Default::default() }).await.unwrap();
    assert!(!iam.check_key(&ctx, &key).await.unwrap().1, "disabled by the edit");
    iam.update_service_account(&ctx, &key, UpdateServiceAccountOpts { status: "enabled".into(), ..Default::default() }).await.unwrap();
    assert_eq!(iam.check_key(&ctx, &key).await.unwrap().0.credentials.secret_key, "a-new-secret-key");
    iam.update_service_account(&ctx, &key, UpdateServiceAccountOpts { status: "disabled".into(), ..Default::default() }).await.unwrap();
    iam.update_service_account(&ctx, &key, UpdateServiceAccountOpts { status: "on".into(), ..Default::default() }).await.unwrap();

    let embedded = UpdateServiceAccountOpts { session_policy: Some(policy_of(WRITE_DATA_POLICY)), ..Default::default() };
    iam.update_service_account(&ctx, &key, embedded).await.unwrap();
    assert!(iam.get_service_account(&ctx, &key).await.unwrap().1.is_some());
    iam.update_service_account(&ctx, &key, UpdateServiceAccountOpts { session_policy: Some(Default::default()), ..Default::default() }).await.unwrap();
    assert!(iam.get_service_account(&ctx, &key).await.unwrap().1.is_none(), "an empty policy removes the embedded one");

    assert!(iam.update_service_account(&ctx, &key, UpdateServiceAccountOpts { secret_key: "short".into(), ..Default::default() }).await.is_err());
    assert!(iam.update_service_account(&ctx, &key, UpdateServiceAccountOpts { status: "dormant".into(), ..Default::default() }).await.is_err());
    assert!(iam.update_service_account(&ctx, &key, UpdateServiceAccountOpts { expiration: Some(Timestamp::now() + Duration::from_secs(30)), ..Default::default() }).await.is_err());
    assert!(iam.update_service_account(&ctx, &key, UpdateServiceAccountOpts { parent_user: "bob".into(), name: "x".into(), ..Default::default() }).await.is_err(), "another parent: the account is absent for the caller");
    assert!(iam.update_service_account(&ctx, "nobody", UpdateServiceAccountOpts { name: "x".into(), ..Default::default() }).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_the_parent_deletes_its_service_accounts() {
    let server = server_with_alice("svc-parent").await;
    let iam = server.iam();
    let ctx = ctx();
    let (credentials, _) = iam.new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts::default()).await.unwrap();
    iam.delete_user(&ctx, "alice", true).await.unwrap();
    assert!(!iam.get_user(&ctx, &credentials.access_key).await.1);
    iam.load(&ctx, false).await.unwrap();
    assert!(iam.list_service_accounts(&ctx, "alice").await.unwrap().is_empty());
}

/// A temporary credential of `parent` valid for an hour, signed with the secret key of the root user.
pub fn temporary_credentials(parent: &str, extra: &[(&str, serde_json::Value)]) -> auth::Credentials {
    let mut claims = serde_json::Map::new();
    claims.insert("exp".to_string(), serde_json::json!((Timestamp::now() + Duration::from_secs(3600)).unix()));
    claims.insert("parent".to_string(), serde_json::json!(parent));
    for (name, value) in extra {
        claims.insert(name.to_string(), value.clone());
    }
    let mut credentials = auth::get_new_credentials_with_metadata(&mut claims, ROOT_SECRET_KEY).unwrap();
    credentials.parent_user = parent.to_string();
    credentials
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_temporary_credential_is_stored_found_decided_for_and_revoked() {
    let server = server_with_alice("sts-life").await;
    let iam = server.iam();
    let ctx = ctx();

    let credentials = temporary_credentials("alice", &[]);
    let key = credentials.access_key.clone();
    iam.set_temp_user(&ctx, &key, credentials.clone(), "").await.unwrap();
    assert!(iam.set_temp_user(&ctx, "", credentials.clone(), "").await.is_err(), "an access key is needed");
    assert!(text(iam.set_temp_user(&ctx, &key, credentials.clone(), "missing").await).contains("not found"));
    assert_eq!(iam.is_temp_user(&key).unwrap(), (true, "alice".to_string()));
    let (shown, session_policy) = iam.get_temporary_account(&ctx, &key).await.unwrap();
    assert!(shown.secret_key.is_empty() && shown.session_token.is_empty());
    assert!(session_policy.is_none());
    assert_eq!(iam.list_sts_accounts(&ctx, "alice").await.unwrap().len(), 1);
    assert_eq!(iam.list_all_access_keys(&ctx).await.unwrap().len(), 1);
    assert!(iam.get_temporary_account(&ctx, "alice").await.is_err(), "a regular user is no temporary account");
    assert!(iam.get_temporary_account(&ctx, "nobody").await.is_err());

    assert!(iam.is_allowed(signed_request(&server, &credentials, get_object("", "data", "x")).await).await, "the temporary credential has the policy of its parent");
    assert!(!iam.is_allowed(signed_request(&server, &credentials, put_object("", "data", "x")).await).await);

    iam.revoke_tokens(&ctx, "alice", "").await.unwrap();
    assert!(!iam.get_user(&ctx, &key).await.1, "a revoked token is gone");
    assert!(iam.revoke_tokens(&ctx, "", "").await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_temporary_credential_may_carry_a_session_policy_or_the_policy_of_a_virtual_parent() {
    let server = server_with_alice("sts-claims").await;
    let iam = server.iam();
    let ctx = ctx();

    let mapped = temporary_credentials("carol-virtual", &[]);
    iam.set_temp_user(&ctx, &mapped.access_key, mapped.clone(), "read-data").await.unwrap();
    assert!(iam.is_allowed(signed_request(&server, &mapped, get_object("", "data", "x")).await).await, "the policy was mapped to the parent when the credential was stored");

    use base64::Engine as _;
    let session = base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(&serde_json::from_str::<serde_json::Value>(READ_DATA_POLICY).unwrap()).unwrap());
    let narrowed = temporary_credentials("alice", &[("sessionPolicy", serde_json::json!(session))]);
    iam.set_temp_user(&ctx, &narrowed.access_key, narrowed.clone(), "").await.unwrap();
    assert!(iam.is_allowed(signed_request(&server, &narrowed, get_object("", "data", "x")).await).await);
    assert!(!iam.is_allowed(signed_request(&server, &narrowed, put_object("", "data", "x")).await).await);
    let (_, embedded) = iam.get_temporary_account(&ctx, &narrowed.access_key).await.unwrap();
    assert!(embedded.is_some());

    iam.revoke_tokens(&ctx, "alice", "other-type").await.unwrap();
    assert!(iam.get_user(&ctx, &narrowed.access_key).await.1, "a token of another revoke type stays");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_temporary_credentials_of_a_deleted_parent_are_deleted_with_it() {
    let server = server_with_alice("sts-parent").await;
    let iam = server.iam();
    let ctx = ctx();
    let credentials = temporary_credentials("alice", &[]);
    iam.set_temp_user(&ctx, &credentials.access_key, credentials.clone(), "").await.unwrap();
    iam.delete_user(&ctx, "alice", true).await.unwrap();
    assert!(!iam.get_user(&ctx, &credentials.access_key).await.1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_temporary_credential_whose_session_policy_cannot_be_read_cannot_be_described() {
    use base64::Engine;
    let server = server_with_alice("sts-bad-session-policy").await;
    let iam = server.iam();
    let ctx = ctx();
    let not_a_policy = base64::engine::general_purpose::STANDARD.encode("this is not a policy");
    {
        let session_policy = not_a_policy.as_str();
        let credentials = temporary_credentials("alice", &[("sessionPolicy", serde_json::json!(session_policy))]);
        let key = credentials.access_key.clone();
        // the credential cannot be stored with such a policy: it is put into the cache the way a damaged record would be loaded
        iam.store().lock().await.iam_sts_accounts_map.insert(key.clone(), UserIdentity { version: 1, credentials, ..Default::default() });

        assert!(iam.get_temp_account(&ctx, &key).await.is_err(), "{session_policy}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_an_authorization_plugin_the_session_policy_of_a_temporary_credential_is_decoded_when_it_is_described() {
    let plugin = s3lite_testkit::http_server::HttpServer::start(|_, _| s3lite_testkit::http_server::Resp::text(200, "{}"));
    let server = TestServer::start_with("sts-plugin-session-policy", crate::server::Setup { pools: 1, config_lines: vec![format!("policy_plugin url={}", plugin.base())], ..Default::default() }).await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    let credentials = temporary_credentials("alice", &[("sessionPolicy", serde_json::json!("this is not base64 !!"))]);
    let key = credentials.access_key.clone();
    iam.set_temp_user(&ctx, &key, credentials, "").await.expect("the plugin decides, nothing is checked when the credential is stored");

    assert!(iam.get_temp_account(&ctx, &key).await.is_err(), "the session policy cannot be decoded");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_policy_mappings_of_virtual_parents_are_listed_from_the_store_they_are_kept_in() {
    let etcd = crate::memory_etcd::MemoryEtcd::new();
    for server in [server_with_alice("sts-list-object").await, TestServer::start_over_etcd("sts-list-etcd", &etcd).await] {
        let (iam, ctx) = (server.iam(), ctx());
        iam.set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
        let mapped = temporary_credentials("carol-virtual", &[]);
        iam.set_temp_user(&ctx, &mapped.access_key, mapped.clone(), "read-data").await.unwrap();
        let everything = iam.query_policy_entities(&ctx, s3lite_services::admin_types::PolicyEntitiesQuery::default()).await.unwrap();
        assert!(format!("{everything:?}").contains("carol-virtual"), "{everything:?}");
        let others = iam.query_policy_entities(&ctx, s3lite_services::admin_types::PolicyEntitiesQuery { users: names(&["someone-else"]), ..Default::default() }).await.unwrap();
        assert!(!format!("{others:?}").contains("carol-virtual"), "{others:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_is_done_to_users_is_refused_for_service_accounts_and_temporary_credentials() {
    let server = server_with_alice("sts-refused").await;
    let (iam, ctx) = (server.iam(), ctx());
    let (account, _) = iam.new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts { access_key: "svc-refused".into(), secret_key: "svc-refused-secret".into(), ..Default::default() }).await.unwrap();
    let temporary = temporary_credentials("alice", &[]);
    iam.set_temp_user(&ctx, &temporary.access_key, temporary.clone(), "").await.unwrap();
    iam.add_users_to_group(&ctx, "devs", names(&["alice"])).await.unwrap();

    for name in [account.access_key.as_str(), temporary.access_key.as_str()] {
        assert!(iam.add_users_to_group(&ctx, "devs", names(&[name])).await.is_err(), "{name} joins no group");
        assert!(iam.remove_users_from_group(&ctx, "devs", names(&[name])).await.1.is_err(), "{name} leaves no group");
        assert!(iam.create_user(&ctx, name, user_request("some-other-secret")).await.is_err(), "{name} is no user to create");
        let _ = iam.set_user_status(&ctx, name, s3lite_services::admin_types::ACCOUNT_DISABLED).await;
        let _ = iam.policy_db_set(&ctx, user_key(name), "read-data").await;
        let _ = iam.policy_db_get(name, &[]).await;
        let _ = iam.get_user_info(&ctx, name).await;
        let _ = iam.delete_user(&ctx, name, true).await;
    }
}
