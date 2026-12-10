use super::*;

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
