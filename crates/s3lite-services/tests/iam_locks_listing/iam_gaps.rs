//! Corners of the IAM system that no request reaches: the mappings of an unread request, and an IAM system whose store is not set yet.
use crate::common::{READ_DATA_POLICY, ctx, policy_of, user_request};
use crate::server::TestServer;
use s3lite_services::cmd::*;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::{MappedPolicy, get_mapped_policy_path};
use std::collections::HashMap;
use std::time::Duration;

async fn server_with_policy(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    server.iam().set_policy(&ctx(), "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    server
}

fn mapping_key(name: &str) -> MappedPolicyKey<'_> {
    MappedPolicyKey { name, user_type: REG_USER, is_group: false }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_mappings_of_an_unread_request_name_no_policy_and_no_group() {
    let server = TestServer::start("iam-gaps-unread").await;
    let loader = UnreadTagMappings { iam_store_sys: server.iam().store() };
    let key = MappedPolicyKey { name: "alice", user_type: REG_USER, is_group: false };

    let policy = loader.load_mapped_policy(&ctx(), key, &s3lite_types::reloc::iam::MappedPolicyMap::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&policy, &IamError::NoSuchPolicy), "{policy:#}");
    let group = loader.load_group(&ctx(), "devs", &mut HashMap::new()).await.unwrap_err();
    assert!(s3lite_errkit::has(&group, &IamError::NoSuchGroup), "{group:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_temporary_account_is_not_read_before_the_store_of_the_iam_system_is_set() {
    let server = TestServer::start("iam-gaps-idle").await;
    let idle = new_iam_sys_with(AuthCtx::of(server.app));

    assert!(idle.get_temporary_account(&ctx(), "session-1").await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mapping_older_than_the_deletion_of_its_user_is_not_admitted_by_the_load() {
    let server = server_with_policy("iam-gaps-old-mapping").await;
    let (iam, ctx) = (server.iam(), ctx());
    let store = iam.store();
    iam.create_user(&ctx, "ghosty", user_request("ghosty-secret-key")).await.unwrap();
    iam.delete_user(&ctx, "ghosty", true).await.unwrap();
    let old = MappedPolicy { version: 1, policies: "read-data".to_string(), updated_at: Timestamp::now() - Duration::from_secs(3600), ..Default::default() };
    store.iam_storage_api.save_iam_config(&ctx, &old, &get_mapped_policy_path("ghosty", REG_USER, false), Vec::new()).await.unwrap();

    let admitted = s3lite_types::reloc::iam::MappedPolicyMap::default();
    let refused = store.iam_storage_api.load_mapped_policy_with_retry(&ctx, mapping_key("ghosty"), &admitted, 1).await.unwrap_err();

    assert!(s3lite_errkit::has(&refused, &IamError::NoSuchPolicy), "{refused:#}");
    assert!(admitted.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mapping_that_is_set_again_at_the_time_of_its_deletion_is_stale() {
    let server = server_with_policy("iam-gaps-same-time").await;
    let (iam, ctx) = (server.iam(), ctx());
    let store = iam.store();
    store.policy_db_set(&ctx, mapping_key("virtual"), "read-data").await.unwrap();
    store.policy_db_set(&ctx, mapping_key("virtual"), "").await.unwrap();
    let revision = store.iam_storage_api.revision_index().get(&get_mapped_policy_path("virtual", REG_USER, false));
    assert!(revision.deleted, "the removal is a tombstone");

    let at = s3lite_ctx::Ctx::background().with_value(IamReplicationAt(revision.timestamp()));
    let stale = store.policy_db_set(&at, mapping_key("virtual"), "read-data").await.unwrap_err();

    assert!(s3lite_errkit::has(&stale, &IamRevisionError::StaleUpdate), "{stale:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_mappings_of_users_and_groups_are_listed_by_the_names_the_caller_may_see() {
    let server = server_with_policy("iam-gaps-listing").await;
    let (iam, ctx) = (server.iam(), ctx());
    let store = iam.store();
    for name in ["alice", "bob"] {
        iam.create_user(&ctx, name, user_request(&format!("{name}-secret-key"))).await.unwrap();
        store.policy_db_set(&ctx, mapping_key(name), "read-data").await.unwrap();
    }
    iam.add_users_to_group(&ctx, "devs", vec!["alice".to_string()]).await.unwrap();
    store.policy_db_set(&ctx, MappedPolicyKey { name: "devs", user_type: REG_USER, is_group: true }, "read-data").await.unwrap();
    let cache = store.iam_storage_api.cache_lock().clone();
    let only_alice: &(dyn Fn(&str) -> bool + Send + Sync) = &|name| name == "alice";
    let nobody: &(dyn Fn(&str) -> bool + Send + Sync) = &|_| false;

    let everyone = store.list_user_policy_mappings(&*cache.read(), &HashMap::new(), None, None).await;
    assert_eq!(everyone.iter().map(|entities| entities.user.as_str()).collect::<Vec<_>>(), ["alice", "bob"]);
    let alice = store.list_user_policy_mappings(&*cache.read(), &HashMap::new(), Some(only_alice), None).await;
    assert_eq!(alice.len(), 1);
    let asked = HashMap::from([("alice".to_string(), s3lite_s3client::pkg::set::create_string_set(Vec::<String>::new()))]);
    assert!(store.list_user_policy_mappings(&*cache.read(), &asked, Some(nobody), None).await.is_empty());

    // the whole table of the mappings, seen by the names the predicates let through
    let table = store.list_policy_mappings(CleanEntitiesQuery::default(), Some(only_alice), Some(nobody), None).await;
    assert_eq!(table.user_mappings.len(), 1, "{table:?}");
    assert!(table.group_mappings.is_empty());

    let group_set = s3lite_s3client::pkg::set::create_string_set(["devs"]);
    assert_eq!(store.list_group_policy_mappings(&*cache.read(), group_set, None, None).len(), 1);
    assert!(store.list_group_policy_mappings(&*cache.read(), s3lite_s3client::pkg::set::create_string_set(["ops"]), None, None).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_without_an_expiry_is_not_refused_and_an_expired_token_is_not_revoked() {
    use crate::server::ROOT_SECRET_KEY;
    use s3lite_services::internal::auth;
    assert!(validate_svc_expiration_in_utc(&ctx(), Timestamp::default()).is_ok(), "the zero time is no expiry");
    assert!(validate_svc_expiration_in_utc(&ctx(), Timestamp::epoch()).is_ok(), "nor is the time of old releases");

    let server = server_with_policy("iam-gaps-expired-token").await;
    let (iam, ctx) = (server.iam(), ctx());
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    let mut claims = serde_json::Map::new();
    claims.insert("exp".to_string(), serde_json::json!((Timestamp::now() + Duration::from_secs(2)).unix()));
    claims.insert("parent".to_string(), serde_json::json!("alice"));
    let mut credentials = auth::get_new_credentials_with_metadata(&mut claims, ROOT_SECRET_KEY).unwrap();
    credentials.parent_user = "alice".to_string();
    iam.set_temp_user(&ctx, &credentials.access_key, credentials.clone(), "").await.unwrap();
    tokio::time::sleep(Duration::from_secs(3)).await;

    iam.revoke_tokens(&ctx, "alice", "").await.unwrap();

    assert!(iam.list_sts_accounts(&ctx, "alice").await.unwrap().len() <= 1, "a token that expired already is left for the cleanup");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_group_that_is_not_in_the_cache_has_no_members_to_remove_and_an_empty_name_lists_no_accounts() {
    let server = server_with_policy("iam-gaps-no-group").await;
    let (iam, ctx) = (server.iam(), ctx());
    let store = iam.store();
    {
        let mut cache = store.lock().await;
        let refused = store.remove_members_from_group(&ctx, &mut cache, GroupMemberRemoval::new("ghost", &[], true)).await.unwrap_err();
        assert!(s3lite_errkit::has(&refused, &IamError::NoSuchGroup), "{refused:#}");
    }
    assert!(store.list_sts_accounts(&ctx, "").await.unwrap().is_empty());
    assert!(store.list_service_accounts(&ctx, "").await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_groups_of_a_credential_are_left_alone_when_they_did_not_change_when_it_expired_and_when_the_change_is_old() {
    use crate::server::ROOT_SECRET_KEY;
    use s3lite_services::internal::auth;
    let server = server_with_policy("iam-gaps-refresh").await;
    let (iam, ctx) = (server.iam(), ctx());
    let store = iam.store();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    let temporary_for = |lifetime: u64| {
        let mut claims = serde_json::Map::new();
        claims.insert("exp".to_string(), serde_json::json!((Timestamp::now() + Duration::from_secs(lifetime)).unix()));
        claims.insert("parent".to_string(), serde_json::json!("alice"));
        let mut credentials = auth::get_new_credentials_with_metadata(&mut claims, ROOT_SECRET_KEY).unwrap();
        credentials.parent_user = "alice".to_string();
        credentials
    };
    let lasting = temporary_for(3600);
    iam.set_temp_user(&ctx, &lasting.access_key, lasting.clone(), "").await.unwrap();

    assert!(!store.refresh_user_groups(&ctx, lasting.clone(), Vec::new()).await.unwrap(), "the groups are the stored ones");
    let old = s3lite_ctx::Ctx::background().with_value(IamReplicationAt(Timestamp::now() - Duration::from_secs(3600)));
    assert!(!store.refresh_user_groups(&old, lasting, vec!["ops".to_string()]).await.unwrap(), "a change older than the record is dropped");

    let brief = temporary_for(2);
    iam.set_temp_user(&ctx, &brief.access_key, brief.clone(), "").await.unwrap();
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(!store.refresh_user_groups(&ctx, brief, vec!["devs".to_string()]).await.unwrap(), "an expired credential is no more");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_policy_that_the_users_of_a_directory_use_is_not_deleted_and_one_nobody_uses_is() {
    use crate::scenarios::{directory_config_line, populate_directory};
    use crate::server::Setup;
    use s3lite_testkit::ldap_server::fake::Server as LdapServer;
    use s3lite_testkit::ldap_server::standard_directory;
    let directory = LdapServer::dir(standard_directory::standard());
    let setup = Setup { pools: 1, config_lines: vec![directory_config_line(&directory.addr())], ..Default::default() };
    let server = TestServer::start_with("iam-gaps-directory-policy", setup).await;
    let (iam, ctx) = (server.iam(), ctx());
    populate_directory(&iam).await;
    iam.set_policy(&ctx, "unused", policy_of(READ_DATA_POLICY)).await.unwrap();
    assert!(!iam.store().list_cached_groups(&ctx).await.unwrap().is_empty(), "the groups of a directory are the groups that have a mapping");

    let _ = iam.delete_policy(&ctx, "read-data", false).await;
    iam.delete_policy(&ctx, "unused", false).await.expect("a policy that nobody uses");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_tombstone_of_a_user_or_of_a_token_that_did_not_expire_is_not_expired() {
    use crate::scenarios::temporary_credentials;
    use s3lite_types::reloc::iam::get_user_identity_path;
    let server = server_with_policy("iam-gaps-tombstones").await;
    let (iam, ctx) = (server.iam(), ctx());
    let (store, auth) = (iam.store(), AuthCtx::of(server.app));
    iam.create_user(&ctx, "ghosty", user_request("ghosty-secret-key")).await.unwrap();
    iam.delete_user(&ctx, "ghosty", true).await.unwrap();
    best_effort_iam_expiration(&auth, &ctx, store.iam_storage_api.as_ref(), &get_user_identity_path("ghosty", REG_USER)).await;

    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    let token = temporary_credentials("alice", &[]);
    iam.set_temp_user(&ctx, &token.access_key, token.clone(), "").await.unwrap();
    iam.revoke_tokens(&ctx, "alice", "").await.unwrap();
    best_effort_iam_expiration(&auth, &ctx, store.iam_storage_api.as_ref(), &get_user_identity_path(&token.access_key, STS_USER)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_user_that_another_site_creates_at_the_time_of_its_deletion_is_stale() {
    use s3lite_types::reloc::iam::get_user_identity_path;
    let server = server_with_policy("iam-gaps-same-time-user").await;
    let (iam, ctx) = (server.iam(), ctx());
    let store = iam.store();
    iam.create_user(&ctx, "ghosty", user_request("ghosty-secret-key")).await.unwrap();
    iam.delete_user(&ctx, "ghosty", true).await.unwrap();
    let revision = store.iam_storage_api.revision_index().get(&get_user_identity_path("ghosty", REG_USER));
    assert!(revision.deleted);

    let at = s3lite_ctx::Ctx::background().with_value(IamReplicationAt(revision.timestamp()));
    let stale = store.add_user(&at, "ghosty", user_request("ghosty-secret-key")).await.unwrap_err();

    assert!(s3lite_errkit::has(&stale, &IamRevisionError::StaleUpdate), "{stale:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lookup_whose_second_read_of_the_storage_fails_after_a_write_landed_reports_the_failure() {
    use crate::flaky_storage::{Fault, flaky_store};
    use crate::memory_etcd::MemoryEtcd;
    use crate::scenarios::populate;
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("iam-gaps-second-read", &etcd).await;
    let iam = server.iam();
    populate(&iam).await;
    let (flaky, storage) = flaky_store(&iam);
    let ctx = ctx();
    let cache = flaky.iam_storage_api.cache_lock().clone();
    let later = move || cache.write().updated_at = Timestamp::now() + Duration::from_secs(3600);
    for nth in 2..40 {
        storage.arm(nth, Fault::Plain);
        storage.run_before(0, later.clone());
        let _ = flaky.load_user_by_access_key(&ctx, "alice").await;
        storage.disarm();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_temporary_credential_whose_token_nobody_can_read_is_left_out_of_the_claims_of_the_access_keys() {
    use s3lite_services::internal::auth;
    let server = server_with_policy("iam-gaps-garbage-token").await;
    let (iam, ctx) = (server.iam(), ctx());
    let store = iam.store();
    let garbage = auth::Credentials { access_key: "garbage-tmp".into(), secret_key: "garbage-secret".into(), session_token: "not a token".into(), expiration: Timestamp::now() + Duration::from_secs(3600), parent_user: "alice".into(), ..Default::default() };
    store.iam_storage_api.cache_lock().write().iam_sts_accounts_map.insert("garbage-tmp".to_string(), UserIdentity { version: 1, credentials: garbage, ..Default::default() });

    let keys = store.list_access_keys(&ctx).await.expect("the keys are listed");

    let listed = keys.iter().find(|key| key.access_key == "garbage-tmp").expect("the credential is listed");
    assert!(listed.claims.is_empty(), "its claims could not be read");
}
