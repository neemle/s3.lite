use s3lite_iam_store::{admin_types, with_iam_replication_time};
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::reloc::iam::{REG_USER, get_group_info_path, get_mapped_policy_path, new_user_identity};
use crate::object::{audit_policy, local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use s3lite_types::domain::types::IamError;
use super::admin_endpoints::{service_credentials, temporary_credentials};

// The policy mappings and group membership of the object backend: what a change refuses before it
// touches storage, and what a failing storage write leaves behind.

#[tokio::test]
async fn attaching_a_policy_for_an_unnamed_account_is_refused() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();

    let key = MappedPolicyKey { name: "", user_type: REG_USER, is_group: false };
    let refused = store.policy_db_update(&ctx, key, vec!["audit".to_string()], true).await.unwrap_err();
    assert!(s3lite_errkit::has(&refused, &RequestError::InvalidArgument), "{refused:#}");
}

#[tokio::test]
async fn detaching_the_last_policy_of_an_account_reports_a_storage_failure_and_keeps_the_mapping() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    let key = MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false };
    store.policy_db_update(&ctx, key, vec!["audit".to_string()], true).await.unwrap();

    // Detaching the last policy replaces the stored mapping with a tombstone, and the record is
    // read before it is replaced: an unreadable mapping is what makes the removal fail.
    objects.fail_next_read(&get_mapped_policy_path("reader", REG_USER, false), StorageError::FaultyDisk);
    let failure = store.policy_db_update(&ctx, key, vec!["audit".to_string()], false).await.unwrap_err();
    assert!(s3lite_errkit::has(&failure, &StorageError::FaultyDisk), "{failure:#}");

    let (mapping, found) = store.get_mapped_policy("reader", false);
    assert!(found, "the mapping is still there after the failed removal");
    assert_eq!(mapping.policies, "audit", "and it still names the policy");
}

#[tokio::test]
async fn the_policies_of_an_account_are_its_own_plus_those_of_its_groups_named_once() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let request = admin_types::AddOrUpdateUserReq {
        secret_key: "unit-test-reader-secret".into(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    };
    store.add_user(&ctx, "reader", request).await.unwrap();
    for name in ["own", "audit", "reports"] {
        store.set_policy(&ctx, name, audit_policy()).await.unwrap();
    }
    store.policy_db_set(&ctx, MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false }, "own,audit").await.unwrap();
    store.add_users_to_group(&ctx, "auditors", Vec::new()).await.unwrap();
    store.policy_db_set(&ctx, MappedPolicyKey { name: "auditors", user_type: REG_USER, is_group: true }, "audit,reports").await.unwrap();

    let mut combined = store.policy_db_get("reader", &["auditors".to_string()]).await.unwrap();
    combined.sort();
    assert_eq!(combined, ["audit", "own", "reports"], "every policy is named once, the group list included");
    assert_eq!(combined.iter().filter(|policy| policy == &"audit").count(), 1, "the group policy the account already has is not added again");
}

#[tokio::test]
async fn a_group_recreated_after_its_deletion_starts_under_the_revocation_boundary_of_the_deleted_one() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.add_users_to_group(&ctx, "auditors", Vec::new()).await.unwrap();
    store.remove_users_from_group(&ctx, "auditors", Vec::new()).await.unwrap();
    let boundary = store.revision_index().get(&get_group_info_path("auditors")).revoked_before.clone();
    assert!(!boundary.is_zero(), "the deletion left a revocation boundary behind");

    store.add_users_to_group(&ctx, "auditors", Vec::new()).await.unwrap();
    let cache = store.rlock();
    let group = cache.iam_groups_map.get("auditors").expect("the recreated group is cached");
    assert_eq!(group.revoked_before, boundary, "the new group carries the boundary of the deleted one");
}

#[tokio::test]
async fn a_derived_account_is_not_a_member_group_removal_may_name() {
    // A service account is cached together with the long-term accounts (list_access_keys and
    // forget_cached_identity both walk iam_users_map for them), and a group may not name one.
    let (storage, _) = local_objects();
    let auth = storage.auth;
    {
        let mut cache = storage.iam_cache.write();
        let account = service_credentials("audit-svc", "reader", "audit-svc", "", crate::keys::token_secret());
        cache.iam_users_map.insert("audit-svc".to_string(), new_user_identity(account));
        // A temporary account cached among the long-term ones: the listings of the store defend
        // against the same key under both kinds, so a group may name neither.
        let token = temporary_credentials(auth, "audit-token", "reader");
        cache.iam_users_map.insert("audit-token".to_string(), new_user_identity(token));
    }
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.add_users_to_group(&ctx, "auditors", Vec::new()).await.unwrap();

    let refused = store.remove_users_from_group(&ctx, "auditors", vec!["audit-svc".to_string()]).await.unwrap_err();
    assert!(s3lite_errkit::has(&refused, &IamError::IAMActionNotAllowed), "{refused:#}");
    let refused = store.remove_users_from_group(&ctx, "auditors", vec!["audit-token".to_string()]).await.unwrap_err();
    assert!(s3lite_errkit::has(&refused, &IamError::IAMActionNotAllowed), "a temporary account cached among the long-term ones is refused the same way");
    let cache = store.rlock();
    assert!(cache.iam_users_map.contains_key("audit-svc"), "the service account is untouched");
    assert!(cache.iam_groups_map.contains_key("auditors"), "and the group is still there");
}

#[tokio::test]
async fn a_temporary_account_is_not_a_member_group_removal_may_name() {
    let (storage, _) = local_objects();
    let auth = storage.auth;
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.add_users_to_group(&ctx, "auditors", Vec::new()).await.unwrap();
    let credentials = temporary_credentials(auth, "audit-token", "reader");
    store.set_temp_user(&ctx, "audit-token", credentials, "").await.unwrap();

    let refused = store.remove_users_from_group(&ctx, "auditors", vec!["audit-token".to_string()]).await.unwrap_err();
    assert!(s3lite_errkit::has(&refused, &IamError::NoSuchUser), "a temporary account is not one a group names");
    let cache = store.rlock();
    assert!(cache.iam_sts_accounts_map.contains_key("audit-token"), "the temporary account is untouched");
}

#[tokio::test]
async fn a_policy_named_only_by_an_account_that_is_gone_is_deleted_and_its_mapping_dropped() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    store.policy_db_set(&ctx, MappedPolicyKey { name: "ghost", user_type: REG_USER, is_group: false }, "audit").await.unwrap();

    store.delete_policy(&ctx, "audit", false).await.unwrap();
    let cache = store.rlock();
    assert!(!cache.iam_user_policy_map.contains_key("ghost"), "the mapping of an account that is not there does not hold the policy");
    assert!(s3lite_errkit::has(&store.get_policy_doc("audit").err().unwrap(), &IamError::NoSuchPolicy));
}

#[tokio::test]
async fn a_replicated_deletion_of_a_policy_that_was_never_stored_is_tolerated() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = with_iam_replication_time(&Ctx::background(), Timestamp::now());

    store.delete_policy(&ctx, "retired", false).await.unwrap();
    assert!(s3lite_errkit::has(&store.get_policy_doc("retired").err().unwrap(), &IamError::NoSuchPolicy));
}