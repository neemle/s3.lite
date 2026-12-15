use crate::object::{local_objects, object_store_sys};
use s3lite_types::cmd::StorageError;
use s3lite_types::reloc::iam::new_user_identity;
use super::admin_endpoints::temporary_credentials;

// The STS mapping listing walks the stored mappings and then adds every parent the cache
// knows about. The walk can fail, and the caller predicate can exclude a parent.

#[tokio::test]
async fn the_sts_mapping_listing_reports_a_failure_of_its_walk() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    objects.fail_next_walk(StorageError::FaultyDisk);

    let error = store.get_all_sts_user_mappings(None).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
}

#[tokio::test]
async fn the_sts_mapping_listing_keeps_only_the_parents_its_predicate_accepts() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let credentials = temporary_credentials(store.auth, "token-key", "directory-reader");
    {
        let mut cache = store.lock().await;
        cache.iam_sts_accounts_map.insert("token-key".to_string(), new_user_identity(credentials));
    }

    let accepted = |name: &str| name != "directory-reader";
    let listed = store.get_all_sts_user_mappings(Some(&accepted)).await.unwrap();
    assert!(listed.is_empty(), "the only parent is excluded by the predicate");

    let listed = store.get_all_sts_user_mappings(None).await.unwrap();
    assert_eq!(listed.get("directory-reader").map(String::as_str), Some(""), "without a predicate the parent is listed");
}
