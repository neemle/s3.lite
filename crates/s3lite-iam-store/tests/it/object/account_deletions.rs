use crate::object::{local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_iam_store::admin_types;
use s3lite_types::cmd::StorageError;
use s3lite_types::reloc::iam::{REG_USER, get_user_identity_path};

// DeleteUsers walks the accounts it knows and reports every deletion that storage refused.

#[tokio::test]
async fn an_unreadable_identity_makes_the_deletion_of_its_account_fail() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.add_user(&ctx, "reader", admin_types::AddOrUpdateUserReq {
        secret_key: "unit-test-reader-secret".into(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    }).await.unwrap();

    objects.fail_next_read(&get_user_identity_path("reader", REG_USER), StorageError::FaultyDisk);
    let error = store.delete_users(&ctx, vec!["reader".to_string()]).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
}