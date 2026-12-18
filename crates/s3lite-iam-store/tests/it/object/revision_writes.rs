use s3lite_iam_store::{IamRevisionError, IamRevisionTarget, admin_types, save_iam_revision, with_iam_replication_time};
use crate::object::{local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_iam_store::internal::auth;
use s3lite_time::Timestamp;
use s3lite_types::domain::types::IamError;
use s3lite_types::reloc::iam::{REG_USER, UserIdentity, get_user_identity_path, new_user_identity};
use s3lite_ports::cmd::iam_cache::IamRecordBoundary;

#[tokio::test]
async fn user_status_edits_normalize_legacy_records_without_overwriting_current_descriptions() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    for (key, description) in [("older-reader", ""), ("current-reader", "Current description")] {
        let mut credentials = auth::create_credentials(key, "unit-test-reader-secret").unwrap();
        credentials.access_key.clear();
        credentials.comment = "Legacy comment".into();
        credentials.description = description.into();
        let identity = new_user_identity(credentials);
        let path = get_user_identity_path(key, REG_USER);
        store.save_iam_config(&ctx, &identity, &path, Vec::new()).await.unwrap();

        let revision = store.set_user_status(&ctx, key, admin_types::ACCOUNT_DISABLED).await.unwrap();
        let mut stored = UserIdentity::default();
        store.load_iam_config(&ctx, &mut stored, &path).await.unwrap();
        assert_eq!(stored.credentials.access_key, key);
        let expected_description = if description.is_empty() { "Legacy comment" } else { description };
        assert_eq!(stored.credentials.description, expected_description);
        assert_eq!(stored.credentials.status, auth::ACCOUNT_OFF);
        assert_eq!(stored.updated_at, revision);
    }
}

#[tokio::test]
async fn edits_of_a_removed_user_distinguish_an_obsolete_replica_event() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let key = "retired-reader";
    let path = get_user_identity_path(key, REG_USER);
    let error = store.set_user_status(&ctx, key, admin_types::ACCOUNT_ENABLED).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchUser));

    let deleted_at = Timestamp::from_secs_nanos(1_700_000_010, 0);
    let tombstone = UserIdentity {
        version: 1, deleted: true, updated_at: deleted_at.clone(), ..Default::default()
    };
    store.save_iam_config(&ctx, &tombstone, &path, Vec::new()).await.unwrap();
    let error = store.set_user_status(&ctx, key, admin_types::ACCOUNT_ENABLED).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchUser));

    let stale = with_iam_replication_time(&ctx, deleted_at.clone());
    let error = store.set_user_status(&stale, key, admin_types::ACCOUNT_ENABLED).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate));

    let later = with_iam_replication_time(&ctx, deleted_at.clone() + std::time::Duration::from_secs(1));
    let error = store.set_user_status(&later, key, admin_types::ACCOUNT_ENABLED).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchUser));
    let mut stored = UserIdentity::default();
    store.load_iam_config(&ctx, &mut stored, &path).await.unwrap();
    assert!(stored.deleted);
    assert_eq!(stored.updated_at, deleted_at);
}

#[tokio::test]
async fn a_replicated_live_user_preserves_the_newest_revocation_boundary() {
    let (store, _) = local_objects();
    let ctx = Ctx::background();
    let key = "reader";
    let path = get_user_identity_path(key, REG_USER);
    let boundary = Timestamp::from_secs_nanos(1_700_000_005, 0);
    let first_revision = Timestamp::from_secs_nanos(1_700_000_010, 0);
    let credentials = auth::create_credentials(key, "unit-test-reader-secret").unwrap();
    let mut snapshot = new_user_identity(credentials.clone());
    let first = with_iam_replication_time(&ctx, first_revision)
        .with_value(IamRecordBoundary(boundary.clone()));
    let target = IamRevisionTarget { path: &path, opts: Vec::new() };
    save_iam_revision(&store.auth, &first, &store, target, &mut snapshot).await.unwrap();
    assert_eq!(snapshot.revoked_before, boundary);

    let later_revision = Timestamp::from_secs_nanos(1_700_000_020, 0);
    let older_boundary = Timestamp::from_secs_nanos(1_700_000_002, 0);
    let later = with_iam_replication_time(&ctx, later_revision.clone())
        .with_value(IamRecordBoundary(older_boundary));
    let mut update = new_user_identity(credentials);
    update.revoked_before = boundary.clone();
    let target = IamRevisionTarget { path: &path, opts: Vec::new() };
    save_iam_revision(&store.auth, &later, &store, target, &mut update).await.unwrap();

    let mut stored = UserIdentity::default();
    store.load_iam_config(&ctx, &mut stored, &path).await.unwrap();
    assert_eq!(stored.revoked_before, boundary);
    assert_eq!(stored.updated_at, later_revision);
    assert!(!stored.deleted);
}
