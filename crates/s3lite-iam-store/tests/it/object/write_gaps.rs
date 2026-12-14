use s3lite_ports::ports::iam::{IAMStorageAPI, MappedPolicyKey};
use s3lite_types::reloc::iam::{
    MappedPolicyMap, REG_USER, UserIdentity, get_mapped_policy_path, get_user_identity_path, new_user_identity,
};
use crate::object::local_objects;
use s3lite_ctx::Ctx;
use s3lite_etcd::cmd::ConfigError;
use s3lite_iam_store::internal::auth;
use s3lite_types::cmd::StorageError;
use std::collections::HashMap;
use s3lite_iam_store::iam_revision::{check_iam_parent_revision, set_iam_parent_revocation_claim};

// What the object store does when a write cannot be made: a record it cannot
// encode, a drive that refuses the write, a listing whose request went away, and
// a parent revision that cannot be read to verify a derived credential.

#[tokio::test]
async fn a_record_of_a_type_the_store_does_not_persist_never_reaches_the_drive() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_user_identity_path("reader", REG_USER);

    let error = store.save_iam_config(&ctx, &42u32, &path, Vec::new()).await.unwrap_err();

    assert!(error.to_string().contains("unsupported IAM record type"), "{error:#}");
    assert!(objects.record(&path).is_none(), "the store wrote what it cannot encode");
}

#[tokio::test]
async fn a_drive_that_refuses_the_write_reports_it_and_keeps_no_record() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_user_identity_path("reader", REG_USER);
    objects.fail_next_write(&path, StorageError::FaultyDisk);

    let identity = new_user_identity(auth::create_credentials("reader", "unit-test-reader-secret").unwrap());
    let error = store.save_iam_config(&ctx, &identity, &path, Vec::new()).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
    assert!(objects.record(&path).is_none());
    let mut loaded = UserIdentity::default();
    let missing = store.load_iam_config(&ctx, &mut loaded, &path).await.unwrap_err();
    assert!(s3lite_errkit::has(&missing, &ConfigError::NotFound), "{missing:#}");
}

#[tokio::test]
async fn listing_policy_documents_for_a_request_that_went_away_reports_the_cancellation() {
    let (store, _) = local_objects();
    let request = Ctx::background().child();
    request.cancel();

    let mut docs = HashMap::new();
    let error = store.load_policy_docs(&request, &mut docs).await.unwrap_err();

    assert!(error.downcast_ref::<s3lite_ctx::CtxError>().is_some(), "the cancellation is reported, not success: {error:#}");
    assert!(docs.is_empty());
}

#[tokio::test]
async fn a_mapped_policy_that_keeps_failing_gives_up_when_the_retries_run_out() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_mapped_policy_path("reader", REG_USER, false);
    objects.fail_next_read(&path, StorageError::FaultyDisk);

    let mapping = MappedPolicyMap::new();
    let error = store.load_mapped_policy_with_retry(&ctx, MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false }, &mapping, 1).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "the last failure is reported, not NoSuchPolicy: {error:#}");
}

#[tokio::test]
async fn a_derived_credential_is_not_verified_when_its_parent_revision_cannot_be_read() {
    let (store, objects) = local_objects();
    let api: &dyn IAMStorageAPI = &store;
    let ctx = Ctx::background();
    let mut credentials = auth::create_credentials("svc-reader", crate::keys::service_secret()).unwrap();
    credentials.parent_user = "boss".to_string();

    objects.fail_next_read(&get_user_identity_path("boss", REG_USER), StorageError::FaultyDisk);
    let error = check_iam_parent_revision(&store.auth, &ctx, api, &credentials).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "a failed read is not proof that the parent is gone: {error:#}");
}

#[tokio::test]
async fn a_parent_revocation_claim_is_not_built_when_the_parent_revision_cannot_be_read() {
    let (store, objects) = local_objects();
    let api: &dyn IAMStorageAPI = &store;
    let ctx = Ctx::background();
    let mut claims = HashMap::new();

    objects.fail_next_read(&get_user_identity_path("boss", REG_USER), StorageError::FaultyDisk);
    let error = set_iam_parent_revocation_claim(&store.auth, &ctx, api, "boss", &mut claims).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
    assert!(claims.is_empty());
}
