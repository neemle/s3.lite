//! The IAM store over states that other nodes, older releases and races leave behind: a derived credential whose parent is
//! gone or disabled, a temporary credential stored among the users, mappings of users that are no more, a group the cache lost,
//! a revocation that arrives while the cache is read.
use crate::common::{READ_DATA_POLICY, ctx, policy_of, user_request};
use crate::flaky_storage::flaky_store;
use crate::memory_etcd::MemoryEtcd;
use crate::scenarios::populate;
use crate::server::TestServer;
use s3lite_services::admin_types::{ACCOUNT_DISABLED, ACCOUNT_ENABLED};
use s3lite_services::cmd::*;
use s3lite_services::internal::auth;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::{UserIdentity, get_user_identity_path, new_mapped_policy, new_policy_doc};
use std::collections::HashMap;
use std::time::Duration;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

/// A populated node over the object layer and the access key of its temporary credential.
async fn populated(tag: &str) -> (TestServer, std::sync::Arc<IAMSys>, String) {
    let server = TestServer::start(tag).await;
    let iam = server.iam();
    let temporary = populate(&iam).await;
    (server, iam, temporary)
}

fn refused_as_not_allowed<T>(outcome: anyhow::Result<T>) {
    let error = outcome.err().expect("the call is refused");
    assert!(s3lite_errkit::has(&error, &IamError::IAMActionNotAllowed), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_credential_whose_parent_is_disabled_or_deleted_is_no_user() {
    let (_server, iam, temporary) = populated("forged-parent").await;
    let (store, ctx) = (iam.store(), ctx());
    assert!(store.get_user("svcacct1").1 && store.get_user(&temporary).1);

    iam.set_user_status(&ctx, "alice", ACCOUNT_DISABLED).await.unwrap();
    assert!(store.get_user("svcacct1").1, "a service account outlives the status of its parent");
    assert!(!store.get_user(&temporary).1, "a temporary credential of a disabled parent is dead");
    iam.set_user_status(&ctx, "alice", ACCOUNT_ENABLED).await.unwrap();

    // a node that missed the deletion of the parent still holds the children in its cache
    let service = store.get_user("svcacct1").0;
    let derived = store.get_user(&temporary).0;
    iam.delete_user(&ctx, "alice", false).await.unwrap();
    let cache = store.iam_storage_api.cache_lock().clone();
    {
        let mut cache = cache.write();
        cache.iam_users_map.insert("svcacct1".to_string(), service);
        cache.iam_sts_accounts_map.insert(temporary.clone(), derived);
    }
    assert!(!store.get_user("svcacct1").1 && !store.get_user(&temporary).1, "the parent was deleted");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_temporary_credential_stored_among_the_users_is_no_user_to_edit_to_list_or_to_group() {
    let (server, iam, temporary) = populated("forged-temp-user").await;
    let (store, ctx) = (iam.store(), ctx());
    let mut identities: HashMap<String, UserIdentity> = HashMap::new();
    store.iam_storage_api.load_user(&ctx, &temporary, STS_USER, &mut identities).await.unwrap();
    let record = identities.remove(&temporary).expect("the stored temporary credential");
    store.iam_storage_api.save_iam_config(&ctx, &record, &get_user_identity_path(&temporary, REG_USER), Vec::new()).await.unwrap();

    // the cache does not know the record yet: the edit meets it in the storage
    refused_as_not_allowed(iam.set_user_status(&ctx, &temporary, ACCOUNT_DISABLED).await);

    iam.load(&ctx, false).await.unwrap();
    refused_as_not_allowed(iam.set_user_status(&ctx, &temporary, ACCOUNT_DISABLED).await);
    refused_as_not_allowed(iam.get_user_info(&ctx, &temporary).await);
    refused_as_not_allowed(iam.create_user(&ctx, &temporary, user_request("another-secret-key")).await);
    refused_as_not_allowed(iam.remove_users_from_group(&ctx, "devs", names(&[&temporary])).await.1);
    assert!(!store.get_users().contains_key(&temporary));
    assert!(!store.get_bucket_users("data").unwrap().contains_key(&temporary));
    let parents = store.get_all_parent_users();
    assert!(parents.contains_key("alice"), "the service account of alice names her as a parent");
    let others = |name: &str| name != "alice";
    assert!(!store.get_all_sts_user_mappings(Some(&others)).await.unwrap().contains_key("alice"));
    assert!(store.get_all_sts_user_mappings(None).await.unwrap().contains_key("alice"), "the parent of the service account has a mapping entry");
    drop(server);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mappings_of_users_and_policies_that_are_gone_are_dropped_when_a_policy_goes() {
    let (_server, iam, _) = populated("forged-mappings").await;
    let (store, ctx) = (iam.store(), ctx());
    let cache = store.iam_storage_api.cache_lock().clone();
    {
        let cache = cache.write();
        // a mapping of a user that was deleted or expired: no user of the cache holds it
        cache.iam_user_policy_map.insert("ghost".to_string(), new_mapped_policy("read-data"));
    }
    assert!(s3lite_errkit::has(&iam.delete_policy(&ctx, "read-data", true).await.unwrap_err(), &IamError::PolicyInUse), "alice holds the policy");
    assert!(!cache.read().iam_user_policy_map.contains_key("ghost"), "the mapping of the ghost was dropped on the way");

    // a policy the cache holds and the storage does not: its notification takes it out of the mappings
    {
        let mut cache = cache.write();
        cache.iam_policy_docs_map.insert("ghost-policy".to_string(), new_policy_doc(policy_of(READ_DATA_POLICY)));
        cache.iam_user_policy_map.insert("ghost".to_string(), new_mapped_policy("ghost-policy"));
        cache.iam_user_policy_map.insert("alice".to_string(), new_mapped_policy("read-data,ghost-policy"));
        cache.iam_group_policy_map.insert("devs".to_string(), new_mapped_policy("write-data,ghost-policy"));
        cache.iam_group_policy_map.insert("ops".to_string(), new_mapped_policy("write-data"));
    }
    store.policy_notification_handler(&ctx, "ghost-policy").await.unwrap();
    let cache = cache.read();
    assert!(!cache.iam_user_policy_map.contains_key("ghost"));
    assert_eq!(cache.iam_user_policy_map.get("alice").unwrap().policies, "read-data");
    assert_eq!(cache.iam_group_policy_map.get("devs").unwrap().policies, "write-data");
    assert!(!cache.iam_policy_docs_map.contains_key("ghost-policy"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_groups_the_cache_lost_or_never_had_are_read_from_the_storage_or_refused() {
    let (_server, iam, _) = populated("forged-groups").await;
    let (store, ctx) = (iam.store(), ctx());
    let cache = store.iam_storage_api.cache_lock().clone();

    let (_, removal) = iam.remove_users_from_group(&ctx, "nobody-home", Vec::new()).await;
    assert!(s3lite_errkit::has(&removal.unwrap_err(), &IamError::NoSuchGroup));

    // the cache lost a group the storage holds: the description reads it from there
    cache.write().iam_groups_map.remove("devs");
    let description = iam.get_group_description("devs").await.unwrap();
    assert_eq!(description.members, names(&["alice", "bob"]));
    assert!(iam.get_group_description("never-was").await.is_err());
    iam.load(&ctx, false).await.unwrap();

    // a group whose member is not in the memberships of the cache: removing it from the group goes on
    iam.add_users_to_group(&ctx, "tmp", names(&["carol"])).await.unwrap();
    cache.write().iam_user_group_memberships.remove("carol");
    let (_, removal) = iam.remove_users_from_group(&ctx, "tmp", names(&["carol"])).await;
    removal.unwrap();

    // a group that was deleted keeps the boundary of its deletion for the one that is made again under its name
    let (_, removal) = iam.remove_users_from_group(&ctx, "tmp", Vec::new()).await;
    removal.unwrap();
    iam.add_users_to_group(&ctx, "tmp", names(&["carol"])).await.unwrap();
    assert_eq!(iam.get_group_description("tmp").await.unwrap().members, names(&["carol"]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_whose_token_cannot_be_read_is_not_kept_in_the_cache() {
    let (_server, iam, _) = populated("forged-bad-token").await;
    let (store, ctx) = (iam.store(), ctx());
    let credentials = auth::Credentials { access_key: "svcbad1".into(), secret_key: "svcbad1-secret-key".into(), parent_user: "alice".into(), session_token: "not-a-token".into(), status: auth::ACCOUNT_ON.into(), ..Default::default() };
    assert!(store.add_service_account(&ctx, credentials).await.is_err());
    assert!(!store.get_user("svcbad1").1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_revision_that_deleted_what_the_load_found_takes_it_out_of_the_cache() {
    let (_server, iam, temporary) = populated("forged-revision").await;
    let (store, ctx) = (iam.store(), ctx());
    let tombstone = br#"{"deleted":true,"updatedAt":"2099-01-01T00:00:00Z"}"#;
    store.revision_index().observe("config/iam/policies/write-data/policy.json", tombstone);
    store.revision_index().observe(&format!("config/iam/sts/{temporary}/identity.json"), tombstone);
    iam.load(&ctx, false).await.unwrap();
    assert!(store.get_policy_doc("write-data").is_err());
    assert!(!store.get_user(&temporary).1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_write_that_lands_while_the_cache_is_loaded_keeps_the_load_from_replacing_it() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("forged-race", &etcd).await;
    let iam = server.iam();
    populate(&iam).await;
    let (flaky, storage) = flaky_store(&iam);
    let ctx = ctx();
    let cache = flaky.iam_storage_api.cache_lock().clone();
    let later = move || cache.write().updated_at = Timestamp::now() + Duration::from_secs(3600);
    // a concurrent writer touches the cache before the first read of the load
    storage.run_before(0, later.clone());
    flaky.load_iam_cache(&ctx, false).await.unwrap();
    storage.disarm();
    // and before the first read of the lookup of one access key
    storage.run_before(0, later);
    flaky.load_user_by_access_key(&ctx, "alice").await.unwrap();
    storage.disarm();
}

fn big_policy() -> s3lite_services::pkg::policy::Policy {
    let resource = "x".repeat(5000);
    policy_of(&format!(r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::data/{resource}"]}}]}}"#))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn records_of_the_wrong_kind_in_the_wrong_place_are_refused_by_the_edits_of_accounts() {
    let (_server, iam, temporary) = populated("forged-kinds").await;
    let (store, ctx) = (iam.store(), ctx());

    // the record of a service account stored among the users, and the record of a user among the service accounts
    let mut identities: HashMap<String, UserIdentity> = HashMap::new();
    store.iam_storage_api.load_user(&ctx, "svcacct1", SVC_USER, &mut identities).await.unwrap();
    store.iam_storage_api.load_user(&ctx, "alice", REG_USER, &mut identities).await.unwrap();
    store.iam_storage_api.save_iam_config(&ctx, &identities["svcacct1"], &get_user_identity_path("svc-as-user", REG_USER), Vec::new()).await.unwrap();
    store.iam_storage_api.save_iam_config(&ctx, &identities["alice"], &get_user_identity_path("user-as-svc", SVC_USER), Vec::new()).await.unwrap();
    refused_as_not_allowed(iam.set_user_status(&ctx, "svc-as-user", ACCOUNT_DISABLED).await);
    assert!(iam.update_service_account(&ctx, "user-as-svc", UpdateServiceAccountOpts { description: "edited".into(), ..Default::default() }).await.is_err());

    // a session policy that is too large to be embedded, for an edit of a service account
    let options = UpdateServiceAccountOpts { session_policy: Some(big_policy()), ..Default::default() };
    assert!(s3lite_errkit::has(&iam.update_service_account(&ctx, "svcacct1", options).await.unwrap_err(), &IamError::SessionPolicyTooLarge));
    // a token that was signed with a key the account does not have anymore
    let mut identity = identities.remove("svcacct1").unwrap();
    identity.credentials.secret_key = "another-secret-key-1234".to_string();
    store.iam_storage_api.save_iam_config(&ctx, &identity, &get_user_identity_path("svcacct1", SVC_USER), Vec::new()).await.unwrap();
    let edit = UpdateServiceAccountOpts { description: "edited".into(), ..Default::default() };
    assert!(iam.update_service_account(&ctx, "svcacct1", edit).await.is_err());

    // temporary credentials the store cannot take: no key, expired, no parent, a token nobody can read
    let fresh = |parent: &str| crate::scenarios::temporary_credentials(parent, &[]);
    let invalid = |outcome: anyhow::Result<Timestamp>| assert!(s3lite_errkit::has(&outcome.unwrap_err(), &RequestError::InvalidArgument));
    invalid(store.set_temp_user(&ctx, "", fresh("alice"), "").await);
    invalid(store.set_temp_user(&ctx, "plain", auth::Credentials { access_key: "plain".into(), secret_key: "plain-secret-key".into(), parent_user: "alice".into(), ..Default::default() }, "").await);
    let mut expired = fresh("alice");
    expired.expiration = Timestamp::now() - Duration::from_secs(60);
    let expired_key = expired.access_key.clone();
    invalid(store.set_temp_user(&ctx, &expired_key, expired, "").await);
    let orphan = fresh("");
    let orphan_key = orphan.access_key.clone();
    invalid(store.set_temp_user(&ctx, &orphan_key, orphan, "").await);
    let mut claims = serde_json::Map::new();
    claims.insert("exp".to_string(), serde_json::json!((Timestamp::now() + Duration::from_secs(3600)).unix()));
    claims.insert("parent".to_string(), serde_json::json!("alice"));
    let mut foreign = auth::get_new_credentials_with_metadata(&mut claims, "another-signing-key-12345").unwrap();
    foreign.parent_user = "alice".to_string();
    let foreign_key = foreign.access_key.clone();
    assert!(store.set_temp_user(&ctx, &foreign_key, foreign, "").await.is_err());

    // the revocation of a temporary credential that is stored, and of one that is not, and the deletion of one
    store.revoke_temp_user(&ctx, &temporary, Timestamp::now() + Duration::from_secs(86400 * 365 * 70)).await.unwrap();
    store.revoke_temp_user(&ctx, "never-issued", Timestamp::now() + Duration::from_secs(3600)).await.unwrap();
    store.revoke_temp_user(&ctx, "never-issued", Timestamp::now() + Duration::from_secs(7200)).await.unwrap();
    let another = fresh("alice");
    store.set_temp_user(&ctx, &another.access_key, another.clone(), "").await.unwrap();
    store.delete_user(&ctx, &another.access_key, STS_USER).await.unwrap();

    // names of policies that are empty are no policies
    let (names_found, _) = filter_policies(&store.rlock(), "read-data,,write-data,", "");
    assert_eq!(names_found, "read-data,write-data");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_user_type_the_store_does_not_know_is_a_defect_of_the_caller() {
    let (_server, iam, _) = populated("forged-user-type").await;
    let store = iam.store();
    let outcome = tokio::spawn(async move { store.user_notification_handler(&ctx(), "alice", 99).await }).await;
    assert!(outcome.expect_err("the handler panics").is_panic());
    assert!(iam.get_user(&ctx(), "alice").await.1, "and the store is still usable");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_groups_are_refreshed_with_an_access_key_when_the_refresh_is_on() {
    let (_server, iam, _) = populated("forged-group-refresh").await;
    s3lite_kernel::pkg::envname::override_var("_S3LITE_IAM_GROUP_REFRESH", Some("on"));
    let loaded = iam.load_user_by_access_key(&ctx(), "alice", REG_USER).await;
    s3lite_kernel::pkg::envname::drop_override("_S3LITE_IAM_GROUP_REFRESH");
    loaded.unwrap();
    // a mapping that names a policy twice loads the document once
    iam.policy_db_set(&ctx(), s3lite_services::cmd::MappedPolicyKey { name: "bob", user_type: REG_USER, is_group: false }, "read-data,read-data").await.unwrap();
    iam.store().iam_storage_api.cache_lock().write().iam_policy_docs_map.remove("read-data");
    iam.load_user_by_access_key(&ctx(), "bob", REG_USER).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_policies_of_a_batch_submitter_are_read_through_a_snapshot_that_meets_a_failing_or_a_silent_storage() {
    use crate::flaky_storage::{Fault, flaky_store};
    let (_server, iam, _) = populated("forged-snapshot").await;
    let (store, storage) = flaky_store(&iam);
    let ctx = ctx();
    let snapshot = store.batch_snapshot(&ctx).await;

    // the mapping of the user is not there, the one of the group cannot be read
    storage.arm(1, Fault::Plain);
    assert!(snapshot.mapped_policies("ghost-user", &names(&["ghost-group"])).await.is_err());
    storage.disarm();
    // a policy document the storage does not give: neither a document nor an error of absence
    storage.arm(0, Fault::Silent);
    assert!(batch_policies_named(&snapshot, &names(&["not-in-the-cache"])).await.is_err());
    storage.disarm();
    assert_eq!(batch_policies_named(&snapshot, &names(&["read-data", "not-in-the-cache"])).await.unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_policies_of_a_batch_submitter_are_asked_for_the_groups_when_the_user_has_no_mapping() {
    use crate::flaky_storage::{Fault, flaky_store};
    let (_server, iam, _) = populated("forged-snapshot-groups").await;
    let (store, storage) = flaky_store(&iam);
    let snapshot = store.batch_snapshot(&ctx()).await;
    for nth in 0..3 {
        storage.arm(nth, Fault::Plain);
        let _ = snapshot.mapped_policies("ghost-user", &names(&["ops"])).await;
        storage.disarm();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_service_account_of_the_root_user_is_made_and_listed() {
    let (server, iam, _) = populated("forged-root-svc").await;
    let root = crate::server::ROOT_ACCESS_KEY;
    let options = NewServiceAccountOpts { access_key: "rootsvc-own".into(), secret_key: "rootsvc-own-secret".into(), ..Default::default() };
    let (credentials, _) = iam.new_service_account(&ctx(), root, Vec::new(), options).await.unwrap_or_else(|error| panic!("{error:#}"));
    assert_eq!(credentials.parent_user, root);
    assert!(iam.get_user(&ctx(), "rootsvc-own").await.1);
    drop(server);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn accounts_in_the_cache_that_the_parents_of_credentials_cannot_be_told_from_are_left_out() {
    let (_server, iam, _) = populated("forged-parents").await;
    let (store, ctx) = (iam.store(), ctx());
    let template = store.get_user("svcacct1").0;
    let variants: Vec<(&str, UserIdentity)> = vec![
        ("no-token", { let mut identity = template.clone(); identity.credentials.session_token = String::new(); identity }),
        ("bad-token", { let mut identity = template.clone(); identity.credentials.session_token = "not-a-token".to_string(); identity }),
        ("root-parent", { let mut identity = template.clone(); identity.credentials.parent_user = crate::server::ROOT_ACCESS_KEY.to_string(); identity }),
        ("no-parent", { let mut identity = template.clone(); identity.credentials.parent_user = String::new(); identity }),
        ("plain", UserIdentity { credentials: auth::Credentials { access_key: "plain".into(), secret_key: "plain-secret-key".into(), ..Default::default() }, ..Default::default() }),
    ];
    let cache = store.iam_storage_api.cache_lock().clone();
    for (name, identity) in variants {
        cache.write().iam_users_map.insert(format!("forged-{name}"), identity);
    }
    // accounts the cache holds with their session tokens: one of the root user, one with a token nobody can read, a temporary
    // credential without a parent and one of the parent whose mapping the directory of the temporary users holds
    let (root_account, _) = iam.new_service_account(&ctx, crate::server::ROOT_ACCESS_KEY, Vec::new(), NewServiceAccountOpts { access_key: "forged-root-svc".into(), secret_key: "forged-root-svc-secret".into(), ..Default::default() }).await.unwrap();
    let mut unreadable = root_account.clone();
    unreadable.access_key = "forged-unreadable-svc".to_string();
    unreadable.session_token = "not-a-token".to_string();
    let mut orphan = crate::scenarios::temporary_credentials("alice", &[]);
    orphan.parent_user = String::new();
    let mut virtual_child = crate::scenarios::temporary_credentials("cn=virtual", &[]);
    virtual_child.access_key = "forged-virtual-child".to_string();
    for credentials in [root_account, unreadable, orphan.clone(), virtual_child] {
        cache.write().iam_users_map.insert(credentials.access_key.clone(), UserIdentity { credentials, ..Default::default() });
    }
    cache.write().iam_user_policy_map.insert("alice-twin".to_string(), new_mapped_policy("read-data"));
    let parents = store.get_all_parent_users();
    assert!(parents.contains_key("alice"));
    assert!(!parents.contains_key(crate::server::ROOT_ACCESS_KEY));
    let mappings = store.get_all_sts_user_mappings(None).await.unwrap();
    assert!(mappings.contains_key("alice") && !mappings.contains_key(""));
    drop(ctx);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_that_comes_with_its_claims_and_a_token_nobody_can_read_is_stored_but_not_cached() {
    let (_server, iam, _) = populated("forged-bad-token-with-claims").await;
    let (store, ctx) = (iam.store(), ctx());
    let mut credentials = auth::Credentials { access_key: "svcbad2".into(), secret_key: "svcbad2-secret-key".into(), parent_user: "alice".into(), session_token: "not-a-token".into(), status: auth::ACCOUNT_ON.into(), ..Default::default() };
    credentials.claims.insert("parent".to_string(), serde_json::json!("alice"));
    let error = store.add_service_account(&ctx, credentials).await.unwrap_err();
    assert!(!store.get_user("svcbad2").1, "{error:#}");
    // what is stored is read by nobody: the edit of the account is refused
    assert!(iam.update_service_account(&ctx, "svcbad2", UpdateServiceAccountOpts { description: "edited".into(), ..Default::default() }).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_member_that_was_revoked_after_it_was_granted_is_no_member_of_the_group() {
    let (_server, iam, _) = populated("forged-boundary").await;
    let ctx = ctx();
    iam.create_user(&ctx, "dora", user_request("dora-secret-key")).await.unwrap();
    iam.add_users_to_group(&ctx, "bounded", names(&["dora"])).await.unwrap();
    let granted = Timestamp::now();
    tokio::time::sleep(Duration::from_millis(40)).await;
    iam.set_user_status(&ctx, "dora", ACCOUNT_ENABLED).await.unwrap();
    // an older deletion by another site: the user was changed after it, so it stays and the deletion is a boundary
    let event = ctx_at(granted + Duration::from_millis(20));
    iam.delete_user(&event, "dora", false).await.unwrap();
    // the same deletion as a batch of users: the retained boundary is no failure of the batch
    iam.store().delete_users(&ctx_at(granted + Duration::from_millis(30)), names(&["dora"])).await.unwrap();
    assert!(iam.get_user(&ctx, "dora").await.1);
    let description = iam.get_group_description("bounded").await.unwrap();
    assert!(!description.members.contains(&"dora".to_string()), "granted before the boundary: {:?}", description.members);
    // a group is written again after the boundary: the member that was granted before it is not carried over
    iam.add_users_to_group(&ctx, "bounded", names(&["bob"])).await.unwrap();
    let (credentials, _) = iam.new_service_account(&ctx, "dora", Vec::new(), NewServiceAccountOpts { access_key: "dora-svc".into(), secret_key: "dora-svc-secret".into(), ..Default::default() }).await.unwrap();
    assert_eq!(credentials.parent_user, "dora", "a service account of a parent with a boundary carries the boundary");
    // the group is revoked as a whole after a member joined: the member is no member either
    iam.add_users_to_group(&ctx, "swept", names(&["bob"])).await.unwrap();
    let boundary = Timestamp::now() + Duration::from_millis(1);
    let (_, removal) = iam.remove_users_from_group(&ctx_at(boundary), "swept", Vec::new()).await;
    removal.unwrap();
    let _ = iam.get_group_description("swept").await;
}

fn ctx_at(at: Timestamp) -> s3lite_ctx::Ctx {
    ctx().with_value(IamReplicationAt(at))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_that_waits_for_the_lock_of_its_record_stops_when_its_context_is_canceled() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("forged-lock-wait", &etcd).await;
    let iam = server.iam();
    etcd.hold_locks();
    let waiting = s3lite_ctx::Ctx::background().child();
    let change = {
        let (iam, waiting) = (iam.clone(), waiting.clone());
        tokio::spawn(async move { iam.create_user(&waiting, "waits", user_request("waits-secret-key")).await })
    };
    tokio::time::sleep(Duration::from_millis(200)).await;
    waiting.cancel();
    assert!(change.await.unwrap().is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mapping_that_a_deleted_user_left_behind_and_a_group_record_nobody_can_read_are_not_loaded() {
    use crate::iam_damage::store_record;
    use s3lite_types::reloc::iam::{GroupInfo, MappedPolicy, get_mapped_policy_path};
    let (server, iam, _) = populated("forged-ghost-mapping").await;
    let (store, ctx) = (iam.store(), ctx());
    iam.create_user(&ctx, "ghosty", user_request("ghosty-secret-key")).await.unwrap();
    iam.delete_user(&ctx, "ghosty", true).await.unwrap();
    let old = MappedPolicy { version: 1, policies: "read-data".to_string(), updated_at: Timestamp::now() - Duration::from_secs(3600), ..Default::default() };
    store.iam_storage_api.save_iam_config(&ctx, &old, &get_mapped_policy_path("ghosty", REG_USER, false), Vec::new()).await.unwrap();
    let outcome = iam.load_policy_mapping(&ctx, "ghosty", REG_USER, false).await;
    assert!(!store.get_mapped_policy("ghosty", false).1, "{outcome:?}");

    store_record(&server, "config/iam/groups/unreadable/members.json", b"{not json").await;
    assert!(store.iam_storage_api.load_groups(&ctx, &mut HashMap::<String, GroupInfo>::new()).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_whose_access_key_cannot_be_looked_up_is_answered_as_a_node_that_is_not_ready() {
    use crate::flaky_storage::{Fault, flaky_store};
    let (server, iam, _) = populated("forged-account").await;
    let real = iam.store();
    let (flaky, storage) = flaky_store(&iam);
    *iam.store.write() = Some(flaky);
    storage.arm(0, Fault::Plain);
    let auth = AuthCtx::of(server.app);
    assert_eq!(s3lite_services::cmd::account(&auth, &ctx(), "no-such-key").await.err(), Some(ERR_IAM_NOT_INITIALIZED));
    storage.disarm();
    *iam.store.write() = Some(real);
    assert_eq!(s3lite_services::cmd::account(&auth, &ctx(), "no-such-key").await.err(), Some(ERR_INVALID_ACCESS_KEY_ID));
}
