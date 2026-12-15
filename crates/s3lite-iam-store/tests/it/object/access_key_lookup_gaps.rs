use crate::object::{local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_types::cmd::StorageError;
use s3lite_types::reloc::iam::{REG_USER, get_user_identity_path};

// The cache rebuild for one access key reads the service-account, regular and temporary
// records of that key in turn. A drive failure on one of them is not an absence: it aborts
// the rebuild instead of reporting the account as missing.

#[tokio::test]
async fn an_access_key_rebuild_reports_the_failure_of_its_regular_user_read() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    objects.fail_next_read(&get_user_identity_path("reader", REG_USER), StorageError::FaultyDisk);

    let error = store.load_user_by_access_key(&ctx, "reader").await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
    assert!(!store.rlock().iam_users_map.contains_key("reader"), "a failed read is not cached as an account");
}
