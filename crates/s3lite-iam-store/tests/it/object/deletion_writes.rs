use crate::object::local_objects;
use s3lite_iam_store::internal::auth;
use s3lite_iam_store::AuthPorts;
use s3lite_iam_store::{
    IAM_PARENT_REVOCATION_CLAIM, IAMObjectStore, IamIdentityEdit, IamRevision, IamRevisionError, IamRevisionTarget,
    IamExpirationCleanupState, SRError, check_iam_parent_revision, expire_iamsts_config, iam_replication_error, load_iam_revision,
    save_iam_revision, set_iam_parent_revocation_claim, with_iam_expiration_cleanup,
};
use s3lite_types::cmd::StorageError;
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::reloc::iam::{REG_USER, STS_USER, UserIdentity, get_mapped_policy_path, get_user_identity_path};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;

/// A store whose parents `gone` and `revoked` carry a tombstone and a revocation boundary.
fn store_with_parents(boundary: &Timestamp) -> (IAMObjectStore, Arc<super::fixture::MemoryObjects>) {
    let (store, objects) = local_objects();
    *store.auth.active_cred().write() = auth::create_credentials("local-root", "unit-test-root-secret").unwrap();
    let gone = IamRevision { deleted: true, ..Default::default() };
    let revoked = IamRevision { revoked_before: boundary.clone(), ..Default::default() };
    for (parent, record) in [("gone", gone), ("revoked", revoked)] {
        let path = get_user_identity_path(parent, REG_USER);
        objects.insert(&path, serde_json::to_vec(&record).unwrap(), Timestamp::now());
    }
    (store, objects)
}

fn child_of(parent: &str) -> auth::Credentials {
    auth::Credentials { parent_user: parent.into(), ..Default::default() }
}

#[tokio::test]
async fn a_new_child_credential_records_the_revocation_boundary_of_its_parent() {
    let boundary = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let (store, _) = store_with_parents(&boundary);
    let ctx = Ctx::background();
    let stale = serde_json::json!("stale");
    for (parent, expected) in [("local-root", None), ("never-seen", None), ("revoked", Some(boundary.clone()))] {
        let mut claims = HashMap::from([(IAM_PARENT_REVOCATION_CLAIM.to_string(), stale.clone())]);
        set_iam_parent_revocation_claim(&store.auth, &ctx, &store, parent, &mut claims).await.unwrap();
        let claim = claims.get(IAM_PARENT_REVOCATION_CLAIM).and_then(|value| value.as_str());
        assert_eq!(claim.map(str::to_owned), expected.map(|at| at.to_rfc3339_nano()), "{parent}");
    }
    let refused = set_iam_parent_revocation_claim(&store.auth, &ctx, &store, "gone", &mut HashMap::new()).await;
    assert!(s3lite_errkit::has(&refused.unwrap_err(), &IamRevisionError::StaleUpdate));
}

#[tokio::test]
async fn a_delayed_child_does_not_outlive_its_deleted_or_revoked_parent() {
    let (store, objects) = store_with_parents(&Timestamp::from_secs_nanos(1_700_000_000, 0));
    let ctx = Ctx::background();
    for parent in ["", "local-root", "never-seen"] {
        check_iam_parent_revision(&store.auth, &ctx, &store, &child_of(parent)).await.unwrap();
    }
    for parent in ["gone", "revoked"] {
        let error = check_iam_parent_revision(&store.auth, &ctx, &store, &child_of(parent)).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate), "{parent}");
    }
    let path = get_user_identity_path("revoked", REG_USER);
    objects.fail_next_read(&path, StorageError::FaultyDisk);
    let error = load_iam_revision(&ctx, &store, &path).await.err().unwrap();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));
    let absent = load_iam_revision(&ctx, &store, "config/iam/users/never-seen/identity.json").await.unwrap();
    assert!(!absent.deleted && absent.revoked_before.is_zero());
}

#[test]
fn a_stale_replication_event_is_dropped_and_other_failures_are_reported() {
    assert!(iam_replication_error(anyhow::Error::new(IamRevisionError::StaleUpdate)).is_none());
    let reported = iam_replication_error(anyhow::Error::new(StorageError::FaultyDisk)).unwrap();
    assert!(s3lite_errkit::find::<_, SRError>(&reported).is_some(), "{reported:#}");
}

#[tokio::test]
async fn expiring_a_token_removes_its_record_and_its_own_mapping() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_user_identity_path("old-token", STS_USER);
    let mapping = get_mapped_policy_path("old-token", STS_USER, false);
    objects.insert(&path, b"{}".to_vec(), Timestamp::now());
    objects.insert(&mapping, b"{}".to_vec(), Timestamp::now());
    objects.fail_next_delete(&mapping, StorageError::FaultyDisk);
    let error = expire_iamsts_config(&ctx, &store, &path).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));
    assert!(objects.record(&path).is_some(), "the record stays while its mapping does");
    expire_iamsts_config(&ctx, &store, &path).await.unwrap();
    assert!(objects.record(&path).is_none() && objects.record(&mapping).is_none());
    objects.insert(&path, b"{}".to_vec(), Timestamp::now());
    expire_iamsts_config(&ctx, &store, &path).await.unwrap();
    let cleanup = with_iam_expiration_cleanup(&ctx);
    let state = |ctx: &Ctx| ctx.value::<Arc<IamExpirationCleanupState>>().map(|state| Arc::as_ptr(&state));
    assert!(state(&ctx).is_none() && state(&cleanup).is_some());
    assert_eq!(state(&with_iam_expiration_cleanup(&cleanup)), state(&cleanup));
}

const ESCAPING: &str = "config/iam/users/../identity.json";

async fn write_escaping(store: &IAMObjectStore, item: &mut (dyn std::any::Any + Send + Sync)) -> anyhow::Result<()> {
    let target = IamRevisionTarget { path: ESCAPING, opts: Vec::new() };
    save_iam_revision(&store.auth, &Ctx::background(), store, target, item).await
}

#[tokio::test]
async fn a_name_that_leaves_its_folder_is_only_removed_and_never_written() {
    let (store, objects) = local_objects();
    let mut record = UserIdentity::default();
    let mut removal = UserIdentity { deleted: true, ..Default::default() };
    for item in [&mut record, &mut removal] {
        let error = write_escaping(&store, item).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{error:#}");
    }
    assert!(objects.record(ESCAPING).is_none());
    let mut edit = IamIdentityEdit {
        user_identity: UserIdentity::default(),
        access_key: "..".into(),
        edit: Box::new(|_| Ok(())),
        unchanged: false,
    };
    let error = write_escaping(&store, &mut edit).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamRevisionError::IdentityGone), "{error:#}");
    objects.insert(ESCAPING, b"{}".to_vec(), Timestamp::now());
    write_escaping(&store, &mut removal).await.unwrap();
}
