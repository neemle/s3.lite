//! What IAM decides and answers when what it reads is damaged, absent or not there yet: policies that cannot be combined,
//! mappings that cannot be read, credentials that carry their policies in their claims, and a system without a store.
use crate::common::{READ_DATA_POLICY, ctx, get_object, policy_of, text, user_request};
use crate::iam_accounts::temporary_credentials;
use crate::iam_damage::store_record;
use crate::server::{ROOT_ACCESS_KEY, TestServer};
use s3lite_services::admin_types;
use s3lite_services::cmd::*;
use s3lite_types::cmd::*;
use s3lite_ports::cmd::*;
use s3lite_services::internal::auth;
use s3lite_services::pkg::policy;
use std::sync::Arc;

fn user_key(name: &str) -> MappedPolicyKey<'_> {
    MappedPolicyKey { name, user_type: REG_USER, is_group: false }
}

fn claims_of(list: &[(&str, serde_json::Value)]) -> std::collections::HashMap<String, serde_json::Value> {
    list.iter().map(|(name, value)| (name.to_string(), value.clone())).collect()
}

/// The user is mapped to the policy by a record in the storage (the policy need not exist), which the node loads.
async fn map_user(server: &TestServer, user: &str, policy_name: &str) {
    let record = format!(r#"{{"version":1,"policy":"{policy_name}"}}"#);
    store_record(server, &format!("config/iam/policydb/users/{user}.json"), record.as_bytes()).await;
    server.iam().load_policy_mapping(&ctx(), user, REG_USER, false).await.unwrap();
}

/// A server with the policy `read-data` and users mapped to a policy that is not there (ghost) and to one that cannot be read.
async fn server_with_unusable_policies(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    let iam = server.iam();
    let ctx = ctx();
    iam.set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    store_record(&server, "config/iam/policies/broken/policy.json", b"{not json").await;
    for (user, mapped) in [("ghost-user", "ghost"), ("broken-user", "broken")] {
        iam.create_user(&ctx, user, user_request("a-secret-key-1234")).await.unwrap();
        map_user(&server, user, mapped).await;
    }
    server
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_policy_that_is_not_there_or_cannot_be_read_allows_nothing_and_adds_nothing_to_the_sets_of_policies() {
    let server = server_with_unusable_policies("edges-unusable").await;
    let iam = server.iam();
    let ctx = ctx();
    let ghost = iam.get_user(&ctx, "ghost-user").await.0.credentials;
    let broken = iam.get_user(&ctx, "broken-user").await.0.credentials;

    for user in [&ghost, &broken] {
        let sets = iam.policy_sets_for_explicit_deny(user).await;
        assert!(sets.len() == 1 && sets[0].is_empty(), "no policy of {} can be combined", user.access_key);
        let sets = iam.unread_tag_policy_sets(user).await;
        assert!(sets.len() == 1 && sets[0].is_empty(), "no cached policy of {}", user.access_key);
        assert!(!iam.is_allowed(get_object(&user.access_key, "data", "x")).await);
    }
    assert!(iam.get_combined_policy(&["broken".to_string()]).await.is_err());
    assert!(!iam.does_policy_allow("broken", get_object("anyone", "data", "x")).await, "a policy that cannot be combined denies");
    assert!(iam.does_policy_allow("read-data", get_object("anyone", "data", "x")).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_user_whose_mapping_cannot_be_read_has_no_policy_sets_and_no_decision() {
    let server = TestServer::start("edges-mapping").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "dora", user_request("dora-secret-key")).await.unwrap();
    store_record(&server, "config/iam/policydb/users/dora.json", b"{not json").await;
    let dora = iam.get_user(&ctx, "dora").await.0.credentials;

    assert!(!iam.is_allowed(get_object("dora", "data", "x")).await, "the policies of the user cannot be told");
    assert!(iam.policy_sets_for_explicit_deny(&dora).await.is_empty());
    assert_eq!(iam.unread_tag_policy_sets(&dora).await.len(), 1, "an unread mapping is no mapping");

    // the mapping of a group of the user cannot be read either
    store_record(&server, "config/iam/policydb/groups/devs.json", b"{not json").await;
    let member = auth::Credentials { access_key: "erin".into(), groups: vec!["devs".to_string()], ..Default::default() };
    assert!(iam.policy_sets_for_explicit_deny(&member).await.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_derived_credential_takes_its_policies_from_its_role_its_parent_or_its_claims() {
    let server = TestServer::start("edges-derived").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    let role = s3lite_kernel::domain::kernel::arn::new_iam_role_arn("some-role", "").unwrap().string();
    let derived = |extra: &[(&str, serde_json::Value)]| auth::Credentials { claims: claims_of(extra), ..temporary_credentials("dave", &[]) };

    // a role that the server does not know maps to no policy; one that is no ARN gives no answer
    let known_role = derived(&[("roleArn", serde_json::json!(role))]);
    assert_eq!(iam.policy_sets_for_explicit_deny(&known_role).await.len(), 1);
    assert_eq!(iam.unread_tag_policy_sets(&known_role).await.len(), 1);
    let bad_role = derived(&[("roleArn", serde_json::json!("not-an-arn"))]);
    assert!(iam.policy_sets_for_explicit_deny(&bad_role).await.is_empty());
    assert!(iam.unread_tag_policy_sets(&bad_role).await.is_empty());

    // a parent without a mapping: the policy claim of the token names them
    let claimed = derived(&[("", serde_json::json!("read-data"))]);
    assert_eq!(iam.policy_sets_for_explicit_deny(&claimed).await[0].len(), 1);
    assert_eq!(iam.unread_tag_policy_sets(&claimed).await[0].len(), 1);

    // a session policy is a set of its own, and a parent that has a mapping needs no claim
    let session = derived(&[(SESSION_POLICY_NAME_EXTRACTED.as_str(), serde_json::json!(READ_DATA_POLICY))]);
    assert_eq!(iam.policy_sets_for_explicit_deny(&session).await.len(), 2);
    assert_eq!(iam.unread_tag_policy_sets(&session).await.len(), 2);

    // the policy claim decides a request of the token too
    let mut request = get_object("tmp-1", "data", "x");
    request.claims = claims_of(&[("parent", serde_json::json!("dave")), ("", serde_json::json!("read-data"))]);
    assert!(iam.is_allowed_sts(request.clone(), "dave").await, "the claim names a policy that allows the read");
    request.claims = claims_of(&[("parent", serde_json::json!("dave"))]);
    assert!(!iam.is_allowed_sts(request, "dave").await, "no mapping and no claim: nothing to evaluate");

    // a parent that has a mapping needs no claim
    iam.create_user(&ctx, "dave", user_request("dave-secret-key")).await.unwrap();
    iam.policy_db_set(&ctx, user_key("dave"), "read-data").await.unwrap();
    assert_eq!(iam.policy_sets_for_explicit_deny(&derived(&[])).await[0].len(), 1);
    iam.set_users_sys_type(iam.get_users_sys_type());
    assert!(iam.identity_record("dave").unwrap().1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_temporary_credential_and_a_service_account_are_decided_for_by_the_policies_of_their_parent() {
    let server = server_with_unusable_policies("edges-parent").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "plain", user_request("plain-secret-key1")).await.unwrap();
    iam.create_user(&ctx, "damaged", user_request("damaged-secret-key")).await.unwrap();
    store_record(&server, "config/iam/policydb/users/damaged.json", b"{not json").await;
    let claims = |parent: &str, extra: &[(&str, serde_json::Value)]| {
        let mut claims = claims_of(&[("parent", serde_json::json!(parent)), ("sa-policy", serde_json::json!("inherited-policy"))]);
        claims.extend(claims_of(extra));
        claims
    };
    let request = |parent: &str, extra: &[(&str, serde_json::Value)]| policy::Args { claims: claims(parent, extra), ..get_object("child", "data", "x") };

    // the owner's children may do what the owner may
    assert!(iam.is_allowed_sts(request(ROOT_ACCESS_KEY, &[]), ROOT_ACCESS_KEY).await);
    assert!(iam.is_allowed_service_account(request(ROOT_ACCESS_KEY, &[]), ROOT_ACCESS_KEY).await);
    // policies that cannot be combined, that are not there, or that the parent has not got
    for parent in ["broken-user", "ghost-user", "plain", "damaged"] {
        assert!(!iam.is_allowed_sts(request(parent, &[]), parent).await, "{parent}");
        assert!(!iam.is_allowed_service_account(request(parent, &[]), parent).await, "{parent}");
    }
    // a claim names the policy of a parent that has none, and a role that is no ARN names none
    let claimed = request("plain", &[("", serde_json::json!(["read-data"]))]);
    assert!(iam.is_allowed_sts(claimed.clone(), "plain").await);
    assert!(iam.is_allowed_service_account(claimed, "plain").await);
    let bad_role = request("plain", &[("roleArn", serde_json::json!("not-an-arn"))]);
    assert!(!iam.is_allowed_sts(bad_role.clone(), "plain").await);
    assert!(!iam.is_allowed_service_account(bad_role, "plain").await);
    let known_role = request("plain", &[("roleArn", serde_json::json!(s3lite_kernel::domain::kernel::arn::new_iam_role_arn("r", "").unwrap().string()))]);
    assert!(!iam.is_allowed_sts(known_role.clone(), "plain").await);
    assert!(!iam.is_allowed_service_account(known_role, "plain").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_system_without_a_store_refuses_every_request_that_needs_one() {
    let server = TestServer::start("edges-bare-iam").await;
    let bare = Arc::new(new_iam_sys_with(AuthCtx::of(server.app)));
    let ctx = ctx();
    assert!(!bare.initialized());
    assert!(bare.info_policy("x").is_err());
    assert!(bare.identity_record("x").is_err());
    assert!(bare.is_temp_user("x").is_err());
    assert!(bare.list_policies(&ctx, "").await.is_err());
    assert!(bare.list_policy_docs(&ctx, "").await.is_err());
    assert!(bare.set_policy(&ctx, "x", policy::Policy::default()).await.is_err());
    assert!(bare.delete_policy(&ctx, "x", false).await.is_err());
    assert!(bare.revoke_tokens(&ctx, "x", "").await.is_err());
    assert!(bare.current_policies("x").await.is_err());
    assert!(bare.delete_user(&ctx, "x", false).await.is_err());
    assert!(bare.create_user(&ctx, "x", user_request("x-secret-key-12")).await.is_err());
    assert!(bare.set_user_status(&ctx, "x", admin_types::ACCOUNT_ENABLED).await.is_err());
    assert!(bare.set_temp_user(&ctx, "x", auth::Credentials::default(), "").await.is_err());
    assert!(bare.list_users(&ctx).await.is_err());
    assert!(bare.list_ldap_users(&ctx).await.is_err());
    assert!(bare.list_bucket_users(&ctx, "b").await.is_err());
    assert!(bare.list_groups(&ctx).await.is_err());
    assert!(bare.list_service_accounts(&ctx, "x").await.is_err());
    assert!(bare.list_sts_accounts(&ctx, "x").await.is_err());
    assert!(bare.list_all_access_keys(&ctx).await.is_err());
    assert!(bare.update_service_account(&ctx, "x", UpdateServiceAccountOpts::default()).await.is_err());
    assert!(bare.get_service_account(&ctx, "x").await.is_err());
    assert!(bare.new_service_account(&ctx, "x", Vec::new(), NewServiceAccountOpts::default()).await.is_err());
    assert!(bare.policy_db_get("x", &[]).await.is_err());
    assert!(bare.get_user_info(&ctx, "x").await.is_err());
    assert!(bare.policy_db_set(&ctx, user_key("x"), "p").await.is_err());
    assert!(bare.policy_db_update_builtin(&ctx, true, admin_types::PolicyAssociationReq::default()).await.is_err());
    assert!(bare.policy_db_update_ldap(&ctx, true, admin_types::PolicyAssociationReq::default()).await.is_err());
    assert!(bare.query_policy_entities(&ctx, admin_types::PolicyEntitiesQuery::default()).await.is_err());
    assert!(bare.query_ldap_policy_entities(&ctx, admin_types::PolicyEntitiesQuery::default()).await.is_err());
    assert!(bare.add_users_to_group(&ctx, "g", Vec::new()).await.is_err());
    assert!(bare.remove_users_from_group(&ctx, "g", Vec::new()).await.1.is_err());
    assert!(bare.set_group_status(&ctx, "g", true).await.is_err());
    assert!(bare.get_group_description("g").await.is_err());
    assert!(text(bare.load_group(&ctx, "g").await).contains("not initialized"));
    assert!(bare.load_policy(&ctx, "p").await.is_err());
    assert!(bare.load_policy_mapping(&ctx, "u", REG_USER, false).await.is_err());
    assert!(bare.load_user_by_access_key(&ctx, "u", REG_USER).await.is_err());
    assert!(bare.load_user_after_delete(&ctx, "u").await.is_err());
    assert!(bare.load_service_account(&ctx, "u").await.is_err());
    assert!(!bare.is_allowed_locally(get_object("u", "b", "o")).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_system_that_has_not_loaded_its_data_looks_a_key_up_in_the_storage() {
    let server = TestServer::start("edges-idle").await;
    let idle = Arc::new(new_iam_sys_with(AuthCtx::of(server.app)));
    idle.init_store(server.objects(), None);
    let ctx = ctx();
    server.iam().create_user(&ctx, "erin", user_request("erin-secret-key")).await.unwrap();

    assert!(idle.check_key(&ctx, "erin").await.unwrap().1, "the user is found in the storage");
    assert!(!idle.check_key(&ctx, "nobody").await.unwrap().1);
    store_record(&server, "config/iam/users/zed/identity.json", b"{not json").await;
    assert!(idle.check_key(&ctx, "zed").await.is_err(), "a record that cannot be read is no answer");
    assert!(idle.get_user_info(&ctx, "erin").await.is_ok());
    assert!(idle.get_user_info(&ctx, "nobody").await.is_err(), "the storage was asked and does not know the user");

    // a request that waits for the data to load is given up with its context
    let gone = ctx.child();
    gone.cancel();
    assert!(idle.list_users(&gone).await.is_err());
    assert!(idle.list_bucket_users(&gone, "b").await.is_err());
    assert!(idle.list_groups(&gone).await.is_err());
    assert!(idle.list_service_accounts(&gone, "erin").await.is_err());
    assert!(idle.list_sts_accounts(&gone, "erin").await.is_err());
    assert!(idle.list_all_access_keys(&gone).await.is_err());
    assert!(idle.query_policy_entities(&gone, admin_types::PolicyEntitiesQuery::default()).await.is_err());
}

fn head_of_request() -> ReqHead {
    let mut headers = ::http::HeaderMap::new();
    headers.insert(::http::header::HOST, "127.0.0.1:9000".parse().unwrap());
    ReqHead::new(&::http::Method::GET, &"/bucket/key".parse::<::http::Uri>().unwrap(), &headers, "10.0.0.1:1234", false)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_caller_that_may_be_allowed_is_told_so_by_who_it_is_and_what_its_policy_sets_hold() {
    use crate::iam_plugin::request_ctx;
    let server = TestServer::start("edges-could-allow").await;
    let auth = AuthCtx::of(server.app);
    let head = head_of_request();
    let target = ObjRef { bucket: "bucket", object: "key" };

    // the owner is allowed, whoever it claims to be
    let owner = request_ctx(&auth::Credentials::default(), true, "bucket");
    assert!(can_potentially_allow_action_with(&auth, &owner, &head, policy::GET_OBJECT_ACTION, target).await);
    // a credential that carries the name of the root user with another parent has no policy, and the root is allowed anything
    let odd = auth::Credentials { access_key: ROOT_ACCESS_KEY.into(), parent_user: "someone".into(), ..Default::default() };
    assert!(can_potentially_allow_action_with(&auth, &request_ctx(&odd, false, "bucket"), &head, policy::GET_OBJECT_ACTION, target).await);

    // an anonymous caller: the statements of the bucket policy that do not name the action ask for no tags
    server.make_bucket("public").await;
    let document = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Deny","Principal":"*","Action":["s3:PutObject"],"Resource":["arn:aws:s3:::public/*"]}]}"#;
    let metadata = server.app.buckets.bucket_metadata_sys.read().clone().unwrap();
    metadata.update(&ctx(), "public", BUCKET_POLICY_CONFIG, document.as_bytes().to_vec()).await.unwrap();
    let anonymous = request_ctx(&auth::Credentials::default(), false, "public");
    assert!(policy_existing_object_tags_with(&auth, &anonymous, &head, policy::GET_OBJECT_ACTION).await.is_empty());
}

#[test]
fn a_derived_credential_that_names_no_session_policy_has_none() {
    assert!(session_policy_of(&auth::Credentials::default(), true).is_none());
    assert!(session_policy_of(&auth::Credentials::default(), false).is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_embeds_the_session_policy_it_was_given_or_inherits_the_policy_of_its_parent() {
    let server = TestServer::start("edges-embedded").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    let create = |name: &'static str, extra: NewServiceAccountOpts| {
        let (iam, ctx) = (iam.clone(), ctx.clone());
        async move {
            let options = NewServiceAccountOpts { access_key: name.into(), secret_key: format!("{name}-secret-key"), ..extra };
            iam.new_service_account(&ctx, "alice", Vec::new(), options).await.unwrap();
            iam.get_service_account(&ctx, name).await.unwrap().1.is_some()
        }
    };
    let claim = |value: serde_json::Value| serde_json::Map::from_iter([(policy::SESSION_POLICY_NAME.to_string(), value)]);

    // an empty session policy is kept, with the default version, when the caller asks to
    let kept = NewServiceAccountOpts { session_policy: Some(policy::Policy::default()), preserve_empty_embedded_policy: true, ..Default::default() };
    assert!(create("sa-kept", kept).await);
    let dropped = NewServiceAccountOpts { session_policy: Some(policy::Policy::default()), ..Default::default() };
    assert!(!create("sa-dropped", dropped).await);
    let versioned = NewServiceAccountOpts { session_policy: Some(policy::Policy { version: "2012-10-17".to_string(), ..Default::default() }), preserve_empty_embedded_policy: true, ..Default::default() };
    assert!(create("sa-versioned", versioned).await);
    // a snapshot of an account carries the encoded policy as a claim: it is kept when it says something
    let raw = NewServiceAccountOpts { preserve_empty_embedded_policy: true, claims: claim(serde_json::json!("e30=")), ..Default::default() };
    assert!(create("sa-raw", raw).await);
    for (name, value) in [("sa-blank", Some(serde_json::json!(""))), ("sa-number", Some(serde_json::json!(1))), ("sa-none", None)] {
        let claims = value.map(claim).unwrap_or_default();
        assert!(!create(name, NewServiceAccountOpts { preserve_empty_embedded_policy: true, claims, ..Default::default() }).await, "{name}");
    }
    // the decoded policy of an old snapshot, and a policy claim next to an explicit policy, are not taken over
    let decoded = serde_json::Map::from_iter([(SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::json!("x")), (policy::SESSION_POLICY_NAME.to_string(), serde_json::json!("e30="))]);
    assert!(!create("sa-old", NewServiceAccountOpts { session_policy: Some(policy::Policy::default()), claims: decoded, ..Default::default() }).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_account_that_is_no_service_account_is_refused() {
    let server = TestServer::start("edges-accounts").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    assert!(iam.get_service_account(&ctx, "alice").await.is_err(), "a user is no service account");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_credential_of_the_site_replicator_is_taken_once_from_the_storage() {
    let server = TestServer::start("edges-replicator").await;
    let iam = server.iam();
    let ctx = ctx();
    let options = NewServiceAccountOpts { access_key: SITE_REPLICATOR_SVC_ACC.to_string(), secret_key: "replicator-secret-key".to_string(), allow_site_replicator_account: true, ..Default::default() };
    iam.new_service_account(&ctx, ROOT_ACCESS_KEY, Vec::new(), options).await.unwrap();
    iam.load(&ctx, false).await.unwrap();
    assert!(server.app.repl.site_replicator_cred.is_valid());
    iam.load(&ctx, false).await.unwrap();
    assert!(server.app.repl.site_replicator_cred.is_valid(), "the second load leaves it as it is");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_policy_is_not_attached_to_a_temporary_user_to_the_root_or_to_a_user_that_is_not_there() {
    let server = TestServer::start("edges-attach").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    let credentials = temporary_credentials("alice", &[]);
    iam.set_temp_user(&ctx, &credentials.access_key, credentials.clone(), "").await.unwrap();
    let attach = |user: &str| admin_types::PolicyAssociationReq { user: user.to_string(), policies: vec!["read-data".to_string()], ..Default::default() };

    for user in [credentials.access_key.as_str(), ROOT_ACCESS_KEY, "nobody"] {
        assert!(iam.policy_db_update_builtin(&ctx, true, attach(user)).await.is_err(), "{user}");
    }
    iam.policy_db_update_builtin(&ctx, true, attach("alice")).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_is_not_made_for_a_parent_that_is_gone_or_nameless_and_is_not_read_from_a_credential_that_is_none() {
    let server = TestServer::start("edges-parents").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "bob", user_request("bob-secret-key")).await.unwrap();
    iam.delete_user(&ctx, "bob", false).await.unwrap();
    assert!(iam.new_service_account(&ctx, "", Vec::new(), NewServiceAccountOpts::default()).await.is_err(), "no parent");
    assert!(iam.new_service_account(&ctx, "bob", Vec::new(), NewServiceAccountOpts::default()).await.is_err(), "the parent was deleted");

    // a temporary credential is no service account, and an embedded policy that cannot be read is an error
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    let temporary = temporary_credentials("alice", &[]);
    iam.set_temp_user(&ctx, &temporary.access_key, temporary.clone(), "").await.unwrap();
    assert!(iam.get_service_account(&ctx, &temporary.access_key).await.is_err());
    let claims = serde_json::Map::from_iter([(policy::SESSION_POLICY_NAME.to_string(), serde_json::json!("!!!"))]);
    let options = NewServiceAccountOpts { access_key: "sa-unreadable".into(), secret_key: "sa-unreadable-secret".into(), preserve_empty_embedded_policy: true, claims, ..Default::default() };
    assert!(iam.new_service_account(&ctx, "alice", Vec::new(), options).await.is_err(), "a session policy claim that is no policy");

    // a group that is not there cannot lose its members
    assert!(iam.remove_users_from_group(&ctx, "no-such-group", Vec::new()).await.1.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_policies_a_batch_job_is_judged_by_follow_from_its_submitter_its_role_and_its_claims() {
    let server = TestServer::start("edges-batch").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    iam.create_user(&ctx, "plain", user_request("plain-secret-key1")).await.unwrap();
    let snapshot = iam.store().batch_snapshot(&ctx).await;
    let request = |claims: &[(&str, serde_json::Value)]| policy::Args { claims: claims_of(claims), ..get_object("job", "data", "x") };
    let job = |parent: &str, temp: bool, claims: &[(&str, serde_json::Value)]| BatchJobPrincipal { access_key: "job".into(), parent_user: parent.into(), temp, service: !temp, claims: claims_of(claims), ..Default::default() };
    let role = s3lite_kernel::domain::kernel::arn::new_iam_role_arn("some-role", "").unwrap().string();
    let judged = |principal: BatchJobPrincipal, args: policy::Args, with_mapped: bool| {
        let (iam, snapshot) = (iam.clone(), &snapshot);
        async move { iam.batch_local_policies(&principal, &args, with_mapped, Some(snapshot)).await }
    };

    // the root account and its children are judged by no mapped policy; the owner by none at all
    let root = BatchJobPrincipal { typ: BATCH_SUBMITTER_ROOT.into(), ..Default::default() };
    assert!(judged(root, request(&[]), true).await.unwrap().0.is_some());
    assert!(judged(job(ROOT_ACCESS_KEY, true, &[]), request(&[]), true).await.unwrap().1.is_none());
    let owner = policy::Args { is_owner: true, ..request(&[]) };
    assert_eq!(judged(job("plain", true, &[]), owner, true).await.unwrap().0.is_none(), true);
    // a role names the policies, and a role that is no ARN is an error
    assert!(judged(job("plain", true, &[]), request(&[("roleArn", serde_json::json!(role))]), true).await.unwrap().0.is_some());
    assert!(judged(job("plain", true, &[]), request(&[("roleArn", serde_json::json!("not-an-arn"))]), true).await.is_err());
    // a parent that has no mapping is judged by the policies of the claims, when there are any
    let claimed = judged(job("plain", false, &[]), request(&[("", serde_json::json!("read-data"))]), true).await.unwrap().0.unwrap();
    assert!(claimed.is_allowed(&get_object("job", "data", "x")));
    let unclaimed = judged(job("plain", false, &[]), request(&[]), true).await.unwrap().0.unwrap();
    assert!(!unclaimed.is_allowed(&get_object("job", "data", "x")));
    // without the mapped policies only a session policy is left
    assert_eq!(judged(job("plain", false, &[]), request(&[]), false).await.unwrap().1.is_none(), true);
    let session = [(SESSION_POLICY_NAME_EXTRACTED.as_str(), serde_json::json!(READ_DATA_POLICY))];
    assert!(judged(job("plain", true, &session), request(&[]), false).await.unwrap().1.is_some());
    let inherits = [("sa-policy", serde_json::json!("inherited-policy"))];
    assert!(judged(job("plain", false, &inherits), request(&[]), false).await.unwrap().1.is_none());
    // a regular user is judged by its own mapping
    let user = BatchJobPrincipal { access_key: "plain".into(), ..Default::default() };
    assert!(judged(user, request(&[]), true).await.unwrap().0.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_of_a_cluster_logs_its_first_load_and_tells_the_peers_of_a_group_and_a_service_account_by_its_handle() {
    let server = TestServer::start("edges-cluster").await;
    server.app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    server.iam().load(&ctx(), true).await.unwrap();

    let handle = server.app.iam.iam_sys.read().clone().unwrap();
    handle.notify_for_group(&ctx(), "some-group").await;
    handle.notify_for_service_account(&ctx(), "some-account").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_batch_job_reads_the_policies_the_cache_lacks_from_the_storage_and_stops_at_one_it_cannot_read() {
    let server = server_with_unusable_policies("edges-batch-lazy").await;
    let iam = server.iam();
    let ctx = ctx();
    let document = PolicyDoc { version: 1, policy: policy_of(READ_DATA_POLICY), ..Default::default() };
    store_record(&server, "config/iam/policies/late/policy.json", &serde_json::to_vec(&document).unwrap()).await;
    iam.create_user(&ctx, "late-user", user_request("late-user-secret")).await.unwrap();
    map_user(&server, "late-user", "late").await;
    let snapshot = iam.store().batch_snapshot(&ctx).await;
    let judged = |user: &'static str| {
        let (iam, snapshot) = (iam.clone(), &snapshot);
        async move { iam.batch_local_policies(&BatchJobPrincipal { access_key: user.into(), ..Default::default() }, &get_object(user, "data", "x"), true, Some(snapshot)).await }
    };

    let late = judged("late-user").await.unwrap().0.unwrap();
    assert!(late.is_allowed(&get_object("late-user", "data", "x")), "the policy was read from the storage");
    let ghost = judged("ghost-user").await.unwrap().0.unwrap();
    assert!(!ghost.is_allowed(&get_object("ghost-user", "data", "x")), "a policy that is confirmed absent takes no part");
    assert!(judged("broken-user").await.is_err(), "a policy that cannot be read could hide a deny");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_batch_job_whose_mappings_cannot_be_read_is_not_judged() {
    let server = TestServer::start("edges-batch-damaged").await;
    let iam = server.iam();
    let ctx = ctx();
    for user in ["dora-batch", "dora-parent"] {
        iam.create_user(&ctx, user, user_request("dora-secret-key")).await.unwrap();
        store_record(&server, &format!("config/iam/policydb/users/{user}.json"), b"{not json").await;
    }
    let snapshot = iam.store().batch_snapshot(&ctx).await;
    let own = BatchJobPrincipal { access_key: "dora-batch".into(), ..Default::default() };
    assert!(iam.batch_local_policies(&own, &get_object("dora-batch", "data", "x"), true, Some(&snapshot)).await.is_err());
    let derived = BatchJobPrincipal { access_key: "job".into(), parent_user: "dora-parent".into(), temp: true, ..Default::default() };
    assert!(iam.batch_local_policies(&derived, &get_object("job", "data", "x"), true, Some(&snapshot)).await.is_err());
}
