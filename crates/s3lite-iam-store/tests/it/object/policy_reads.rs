use s3lite_iam_store::AppState;
use s3lite_types::reloc::iam::{
    LDAP_USERS_SYS_TYPE, REG_USER, get_mapped_policy_path, get_policy_doc_path, new_mapped_policy, new_policy_doc,
    new_user_identity,
};
use crate::object::{audit_policy, fixture, local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_iam_store::{AuthCtx, new_iam_object_store};
use s3lite_iam_store::internal::auth;
use s3lite_types::cmd::StorageError;
use s3lite_types::domain::types::IamError;
use std::sync::Arc;
use super::admin_endpoints::{service_credentials, temporary_credentials};

// The read side of the store: what an admin sees for the accounts of the site, and how a policy
// that is not in the cache yet is merged and kept.

#[tokio::test]
async fn a_policy_merged_from_storage_is_kept_in_the_cache() {
    let (storage, _) = local_objects();
    let ctx = Ctx::background();
    storage.save_iam_config(&ctx, &new_policy_doc(audit_policy()), &get_policy_doc_path("audit"), Vec::new()).await.unwrap();

    let store = object_store_sys(storage);
    let (names, merged) = store.merge_all_policies("audit").await.unwrap();
    assert_eq!(names, "audit");
    assert_eq!(merged, audit_policy());
    assert!(store.rlock().iam_policy_docs_map.contains_key("audit"), "the merge keeps the document it had to read");
}

#[tokio::test]
async fn the_account_listings_and_lookups_leave_out_the_derived_accounts() {
    let (storage, _) = local_objects();
    let mut cache = storage.iam_cache.write();
    cache.iam_users_map.insert("reader".to_string(), new_user_identity(auth::create_credentials("reader", "unit-test-reader-secret").unwrap()));
    cache.iam_users_map.insert("audit-svc".to_string(), new_user_identity(service_credentials("audit-svc", "reader", "audit-svc", "", crate::keys::token_secret())));
    cache.iam_users_map.insert("audit-token".to_string(), new_user_identity(temporary_credentials(storage.auth, "audit-token", "reader")));
    cache.iam_user_policy_map.insert("reader".to_string(), new_mapped_policy("audit"));
    cache.iam_policy_docs_map.insert("audit".to_string(), new_policy_doc(audit_policy()));
    drop(cache);

    let store = object_store_sys(storage);
    assert_eq!(store.get_users().keys().map(String::as_str).collect::<Vec<_>>(), ["reader"],
        "a service account and a session are not accounts of the site");
    assert_eq!(store.get_bucket_users("audit").unwrap().keys().map(String::as_str).collect::<Vec<_>>(), ["reader"],
        "and the bucket listing leaves them out too");

    for derived in ["audit-svc", "audit-token"] {
        let refused = store.get_user_info(derived).await.unwrap_err();
        assert!(s3lite_errkit::has(&refused, &IamError::IAMActionNotAllowed), "{derived}: {refused:#}");
    }
}

#[tokio::test]
async fn a_directory_account_is_known_by_the_mapping_of_its_session() {
    let app = Box::leak(Box::new(AppState::new()));
    let storage = new_iam_object_store(Some(Arc::new(fixture::MemoryObjects::default())), LDAP_USERS_SYS_TYPE.to_owned(), AuthCtx::of(app));
    let parent = "uid=reader,dc=example";
    storage.iam_cache.write().iam_sts_policy_map.insert(parent.to_string(), new_mapped_policy("audit"));

    let store = object_store_sys(storage);
    let info = store.get_user_info(parent).await.unwrap();
    assert_eq!(info.policy_name, "audit", "the directory account is named by the mapping of its session, not by a local record");
    assert!(info.member_of.is_empty(), "and it has no group of the site");
}

#[tokio::test]
async fn the_notification_of_a_deleted_mapping_clears_the_cached_one() {
    let (storage, _) = local_objects();
    storage.iam_cache.write().iam_user_policy_map.insert("reader".to_string(), new_mapped_policy("audit"));

    let store = object_store_sys(storage);
    store.policy_mapping_notification_handler(&Ctx::background(), "reader", false, REG_USER).await.unwrap();
    assert!(!store.rlock().iam_user_policy_map.contains_key("reader"), "the storage says the mapping is gone, so the cache must agree");
}

#[tokio::test]
async fn a_mapping_that_still_names_a_deleted_policy_takes_no_part_in_the_merge() {
    let (storage, _) = local_objects();
    let ctx = Ctx::background();
    storage.save_iam_config(&ctx, &new_policy_doc(audit_policy()), &get_policy_doc_path("audit"), Vec::new()).await.unwrap();
    storage.iam_cache.write().iam_policy_docs_map.insert("audit".to_string(), new_policy_doc(audit_policy()));

    let store = object_store_sys(storage);
    let (names, merged) = store.merge_all_policies("audit,gone").await.unwrap();
    assert_eq!(names, "audit", "the policy that storage does not have is left out of the merge");
    assert_eq!(merged, audit_policy());
    assert_eq!(store.rlock().iam_policy_docs_map.keys().map(String::as_str).collect::<Vec<_>>(), ["audit"],
        "and the merge had nothing new to add to the cache");
}

#[tokio::test]
async fn a_directory_account_with_a_mapping_of_its_own_is_found_by_it() {
    let app = Box::leak(Box::new(AppState::new()));
    let storage = new_iam_object_store(Some(Arc::new(fixture::MemoryObjects::default())), LDAP_USERS_SYS_TYPE.to_owned(), AuthCtx::of(app));
    let parent = "uid=reader,dc=example";
    storage.iam_cache.write().iam_user_policy_map.insert(parent.to_string(), new_mapped_policy("audit"));

    let store = object_store_sys(storage);
    let info = store.get_user_info(parent).await.unwrap();
    assert_eq!(info.policy_name, "audit", "the mapping of the directory account itself answers the lookup");
}

#[tokio::test]
async fn the_notification_of_a_live_mapping_replaces_the_cached_one() {
    let (storage, _) = local_objects();
    let ctx = Ctx::background();
    storage.save_iam_config(&ctx, &new_mapped_policy("audit"), &get_mapped_policy_path("reader", REG_USER, false), Vec::new()).await.unwrap();
    storage.iam_cache.write().iam_user_policy_map.insert("reader".to_string(), new_mapped_policy("stale"));

    let store = object_store_sys(storage);
    store.policy_mapping_notification_handler(&ctx, "reader", false, REG_USER).await.unwrap();
    assert_eq!(store.rlock().iam_user_policy_map.get("reader").unwrap().policies, "audit", "the notification republishes what storage holds");
}

#[tokio::test]
async fn the_notification_of_an_unreadable_mapping_is_reported() {
    let (storage, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_mapped_policy_path("reader", REG_USER, false);
    storage.save_iam_config(&ctx, &new_mapped_policy("audit"), &path, Vec::new()).await.unwrap();
    objects.fail_next_read(&path, StorageError::FaultyDisk);

    let store = object_store_sys(storage);
    let error = store.policy_mapping_notification_handler(&ctx, "reader", false, REG_USER).await.unwrap_err();
    assert!(error.to_string().contains("drive is faulty"), "a mapping that could not be read is not treated as deleted: {error:#}");
}