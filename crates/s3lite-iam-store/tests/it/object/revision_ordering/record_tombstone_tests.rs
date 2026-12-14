use s3lite_erasure::cmd::TIME_SENTINEL;
use s3lite_iam_store::{
    IamExpireIdentity, IamGroupRevocation, IamIdentityCreate, IamRevisionError, IamRevisionTarget, IamUserRevocation,
    marshal_iam_any, save_iam_revision, with_iam_replication_time,
};
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::reloc::iam::{
    GroupInfo, IAM_CONFIG_POLICY_DB_PREFIX, IamRevision, MappedPolicy, PolicyDoc, REG_USER, STS_USER, SVC_USER,
    UserIdentity, get_group_info_path, get_mapped_policy_path, get_policy_doc_path, get_user_identity_path,
    new_user_identity,
};
use crate::object::{audit_policy, local_objects};
use crate::object::revision_ordering::UnlockedStore;
use s3lite_ctx::Ctx;
use s3lite_etcd::cmd::ConfigError;
use s3lite_iam_store::internal::auth;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

#[tokio::test]
async fn a_store_of_another_kind_is_written_without_a_revision_lock() {
    let (store, _) = local_objects();
    let auth = store.auth;
    let storage = UnlockedStore { inner: store, reads: AtomicUsize::new(0), fail_after_reads: usize::MAX };
    let ctx = Ctx::background();
    let path = get_user_identity_path("reader", REG_USER);
    let mut identity = new_user_identity(auth::create_credentials("reader", "unit-test-reader-secret").unwrap());

    save_iam_revision(&auth, &ctx, &storage, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut identity).await.unwrap();

    let mut stored = UserIdentity::default();
    storage.inner.load_iam_config(&Ctx::background(), &mut stored, &path).await.unwrap();
    assert_eq!(stored.credentials.access_key, "reader");
    assert!(!stored.deleted);
}

#[tokio::test]
async fn a_create_refuses_when_the_stored_record_cannot_be_read() {
    let (store, objects) = local_objects();
    let auth = store.auth;
    let path = get_user_identity_path("dup-key", SVC_USER);
    let removed = UserIdentity { version: 1, deleted: true, ..Default::default() };
    objects.insert(&path, marshal_iam_any(&removed).unwrap(), Timestamp::now());
    let storage = UnlockedStore { inner: store, reads: AtomicUsize::new(0), fail_after_reads: 1 };
    let ctx = Ctx::background();
    let mut create = IamIdentityCreate { user_identity: new_user_identity(auth::create_credentials("dup-key", crate::keys::service_secret()).unwrap()) };

    let error = save_iam_revision(&auth, &ctx, &storage, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut create).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "an unreadable record is not an absent one");
    let mut stored = UserIdentity::default();
    storage.inner.load_iam_config(&Ctx::background(), &mut stored, &path).await.unwrap();
    assert!(stored.deleted, "the create stopped before anything was written");
}

#[tokio::test]
async fn the_replay_of_an_expired_sts_tombstone_removes_the_token_it_still_tracks() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_user_identity_path("old-token", STS_USER);
    let mapping = get_mapped_policy_path("old-token", STS_USER, false);
    let expired = UserIdentity { version: 1, deleted: true, expires_at: Timestamp::from_secs_nanos(1_700_000_000, 0), ..Default::default() };
    objects.insert(&path, marshal_iam_any(&expired).unwrap(), Timestamp::now());
    objects.insert(&mapping, marshal_iam_any(&MappedPolicy { policies: "audit".into(), ..Default::default() }).unwrap(), Timestamp::now());

    save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut IamExpireIdentity {}).await.unwrap();

    let mut again = UserIdentity::default();
    assert!(store.load_iam_config(&ctx, &mut again, &path).await.is_err(), "the token is gone");
    let mut policy = MappedPolicy::default();
    assert!(store.load_iam_config(&ctx, &mut policy, &mapping).await.is_err(), "and its mapping with it");
}

#[tokio::test]
async fn a_tombstone_that_tracks_no_expired_token_is_left_where_it_is() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let paths = [
        (get_user_identity_path("sentinel-token", STS_USER), UserIdentity { version: 1, deleted: true, ..Default::default() }),
        (get_user_identity_path("live-token", STS_USER), UserIdentity { version: 2, deleted: true, expires_at: Timestamp::now() + Duration::from_secs(600), ..Default::default() }),
        (get_user_identity_path("reusable", REG_USER), UserIdentity { version: 3, deleted: true, expires_at: Timestamp::from_secs_nanos(1_700_000_000, 0), ..Default::default() }),
    ];
    for (path, record) in &paths {
        objects.insert(path, marshal_iam_any(record).unwrap(), Timestamp::now());
    }

    for (path, record) in &paths {
        save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path, opts: Vec::new() }, &mut IamExpireIdentity {}).await.unwrap();
        let mut again = UserIdentity::default();
        store.load_iam_config(&ctx, &mut again, path).await.unwrap();
        assert_eq!(again.version, record.version, "{path} still carries the tombstone it had");
    }
}

#[tokio::test]
async fn an_expiry_of_a_live_or_absent_record_writes_nothing() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let absent = get_user_identity_path("never-created", STS_USER);
    save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path: &absent, opts: Vec::new() }, &mut IamExpireIdentity {}).await.unwrap();
    let mut stored = UserIdentity::default();
    assert!(s3lite_errkit::has(&store.load_iam_config(&ctx, &mut stored, &absent).await.unwrap_err(), &ConfigError::NotFound));

    let live = get_user_identity_path("still-valid", STS_USER);
    let record = UserIdentity { version: 7, updated_at: Timestamp::from_secs_nanos(1_700_000_010, 0), ..Default::default() };
    objects.insert(&live, marshal_iam_any(&record).unwrap(), Timestamp::now());
    save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path: &live, opts: Vec::new() }, &mut IamExpireIdentity {}).await.unwrap();
    let mut stored = UserIdentity::default();
    store.load_iam_config(&ctx, &mut stored, &live).await.unwrap();
    assert_eq!(stored.version, 7, "a credential that has not expired is not reclaimed");
}

#[tokio::test]
async fn a_group_revocation_refuses_when_the_stored_group_cannot_be_read() {
    let (store, objects) = local_objects();
    let auth = store.auth;
    let path = get_group_info_path("readers");
    let group = GroupInfo { version: 3, members: vec!["reader".into()], ..Default::default() };
    objects.insert(&path, marshal_iam_any(&group).unwrap(), Timestamp::now());
    let storage = UnlockedStore { inner: store, reads: AtomicUsize::new(0), fail_after_reads: 1 };
    let ctx = Ctx::background();

    let error = save_iam_revision(&auth, &ctx, &storage, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut IamGroupRevocation { require_empty: true, ..Default::default() }).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));
    let mut stored = GroupInfo::default();
    storage.inner.load_iam_config(&Ctx::background(), &mut stored, &path).await.unwrap();
    assert_eq!(stored.version, 3, "the group was not revoked by the failed write");
}

#[tokio::test]
async fn a_replicated_revocation_older_than_the_stored_record_is_refused() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let stored_at = Timestamp::from_secs_nanos(1_700_000_020, 0);
    let event = Timestamp::from_secs_nanos(1_700_000_010, 0);

    let removed = get_user_identity_path("gone-reader", REG_USER);
    objects.insert(&removed, marshal_iam_any(&UserIdentity { version: 1, deleted: true, updated_at: stored_at.clone(), ..Default::default() }).unwrap(), Timestamp::now());
    let error = save_iam_revision(&store.auth, &with_iam_replication_time(&ctx, event.clone()), &store, IamRevisionTarget { path: &removed, opts: Vec::new() }, &mut IamUserRevocation::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate), "the account is already a tombstone");

    let boundary = get_user_identity_path("revoked-reader", REG_USER);
    objects.insert(&boundary, marshal_iam_any(&UserIdentity { version: 1, revoked_before: event.clone(), updated_at: stored_at.clone(), ..Default::default() }).unwrap(), Timestamp::now());
    let error = save_iam_revision(&store.auth, &with_iam_replication_time(&ctx, event), &store, IamRevisionTarget { path: &boundary, opts: Vec::new() }, &mut IamUserRevocation::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate), "the boundary it carries was already reached");
}

#[tokio::test]
async fn a_policy_document_is_ordered_by_the_same_revision_protocol() {
    let (store, _) = local_objects();
    let ctx = Ctx::background();
    let path = get_policy_doc_path("audit");
    let mut doc = PolicyDoc { version: 1, policy: audit_policy(), ..Default::default() };

    save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut doc).await.unwrap();

    let mut stored = PolicyDoc::default();
    store.load_iam_config(&Ctx::background(), &mut stored, &path).await.unwrap();
    assert_eq!(stored.policy, audit_policy());
    assert!(!stored.update_date.is_zero(), "the write gave the document its revision");
}

#[tokio::test]
async fn a_record_that_is_not_an_iam_record_is_refused_before_anything_is_written() {
    let (store, _) = local_objects();
    let ctx = Ctx::background();
    let path = get_policy_doc_path("not-a-record");

    let error = save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut IamRevision::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a revision has no revision of its own");
    let mut stored = PolicyDoc::default();
    assert!(s3lite_errkit::has(&store.load_iam_config(&Ctx::background(), &mut stored, &path).await.unwrap_err(), &ConfigError::NotFound));
}

#[tokio::test]
async fn a_sts_tombstone_carries_the_expiry_of_the_token_it_revokes() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let stored_at = Timestamp::from_secs_nanos(1_700_000_010, 0);
    let cases = [
        ("sentinel", UserIdentity { version: 1, updated_at: stored_at.clone(), credentials: auth::Credentials { expiration: TIME_SENTINEL.clone(), ..Default::default() }, ..Default::default() }, UserIdentity { version: 1, deleted: true, ..Default::default() }, true),
        ("already-late", UserIdentity { version: 1, updated_at: stored_at.clone(), credentials: auth::Credentials { expiration: Timestamp::from_secs_nanos(1_700_000_000, 0), ..Default::default() }, ..Default::default() }, UserIdentity { version: 1, deleted: true, expires_at: Timestamp::from_secs_nanos(1_800_000_000, 0), ..Default::default() }, false),
        ("carried", UserIdentity { version: 1, updated_at: stored_at.clone(), expires_at: Timestamp::now() + Duration::from_secs(3600), ..Default::default() }, UserIdentity { version: 1, deleted: true, ..Default::default() }, false),
    ];
    for (name, previous, tombstone, _) in &cases {
        let path = get_user_identity_path(name, STS_USER);
        objects.insert(&path, marshal_iam_any(previous).unwrap(), Timestamp::now());
        let mut record = tombstone.clone();
        save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut record).await.unwrap();

        let mut stored = UserIdentity::default();
        store.load_iam_config(&Ctx::background(), &mut stored, &path).await.unwrap();
        assert!(stored.deleted);
        if *name == "sentinel".to_string() {
            assert!(stored.expires_at.is_zero(), "a token without a signed lifetime is forgotten at once");
        } else {
            assert!(!stored.expires_at.is_zero(), "{name}: the key may only be forgotten after its token died");
        }
    }
    let mut carried = UserIdentity::default();
    store.load_iam_config(&Ctx::background(), &mut carried, &get_user_identity_path("carried", STS_USER)).await.unwrap();
    assert_eq!(carried.expires_at, cases[2].1.expires_at, "the expiry of the stored token is carried by the tombstone");
}

#[tokio::test]
async fn a_mapping_of_an_unknown_kind_has_no_parent_to_check() {
    let (store, _) = local_objects();
    let ctx = Ctx::background();
    let path = String::from(IAM_CONFIG_POLICY_DB_PREFIX) + "unknown-kind/odd.json";
    let mut mapping = MappedPolicy { version: 1, policies: "audit".into(), ..Default::default() };

    save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut mapping).await.unwrap();

    let mut stored = MappedPolicy::default();
    store.load_iam_config(&Ctx::background(), &mut stored, &path).await.unwrap();
    assert_eq!(stored.policies, "audit");
}

#[tokio::test]
async fn a_tombstone_replacing_an_sts_tombstone_is_not_refused_as_an_obsolete_create() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_user_identity_path("dead-token", STS_USER);
    let removed = UserIdentity { version: 5, deleted: true, updated_at: Timestamp::from_secs_nanos(1_700_000_010, 0), ..Default::default() };
    objects.insert(&path, marshal_iam_any(&removed).unwrap(), Timestamp::now());

    let mut again = UserIdentity { version: 9, deleted: true, ..Default::default() };
    save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut again).await.unwrap();

    let mut stored = UserIdentity::default();
    store.load_iam_config(&Ctx::background(), &mut stored, &path).await.unwrap();
    assert_eq!(stored.version, 5, "an already-applied tombstone is acknowledged, not rewritten");
}
