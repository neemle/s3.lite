use s3lite_iam_store::{
    IamGroupRevocation, IamIdentityEdit, IamRevisionTarget, marshal_iam_any, save_iam_revision,
    with_iam_replication_time,
};
use s3lite_types::reloc::iam::{
    GroupInfo, MappedPolicy, REG_USER, SVC_USER, UserIdentity, get_group_info_path, get_mapped_policy_path,
    get_user_identity_path,
};
use crate::object::local_objects;
use crate::object::revision_ordering::UnlockedStore;
use s3lite_ctx::Ctx;
use s3lite_etcd::cmd::ConfigError;
use s3lite_iam_store::internal::auth;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use s3lite_types::domain::types::IamError;
use std::collections::HashMap;
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

// An identity read that fails for a reason other than absence is not a gone identity: the
// edit is refused with what storage reported, and nothing is written.
#[tokio::test]
async fn an_edit_refuses_when_the_stored_record_cannot_be_read() {
    let (store, _) = local_objects();
    let auth = store.auth;
    let storage = UnlockedStore { inner: store, reads: AtomicUsize::new(0), fail_after_reads: 1 };
    let ctx = Ctx::background();
    let path = get_user_identity_path("reader", REG_USER);
    let mut edit = IamIdentityEdit {
        user_identity: UserIdentity::default(),
        access_key: "reader".into(),
        edit: Box::new(|identity| { identity.credentials.status = auth::ACCOUNT_OFF.into(); Ok(()) }),
        unchanged: false,
    };

    let error = save_iam_revision(&auth, &ctx, &storage, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut edit).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "an unreadable record is not a gone one");
    let mut stored = UserIdentity::default();
    assert!(s3lite_errkit::has(&storage.inner.load_iam_config(&Ctx::background(), &mut stored, &path).await.unwrap_err(), &ConfigError::NotFound));
}

#[tokio::test]
async fn a_group_that_is_already_a_tombstone_is_not_checked_for_members() {
    let (store, _) = local_objects();
    let ctx = Ctx::background();
    let path = get_group_info_path("readers");
    let removed = GroupInfo { version: 5, deleted: true, members: vec!["reader".into()], updated_at: Timestamp::from_secs_nanos(1_700_000_010, 0), ..Default::default() };
    store.save_iam_config(&ctx, &removed, &path, Vec::new()).await.unwrap();

    save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut IamGroupRevocation { require_empty: true, ..Default::default() }).await.unwrap();

    let mut stored = GroupInfo::default();
    store.load_iam_config(&Ctx::background(), &mut stored, &path).await.unwrap();
    assert_eq!(stored.version, 5, "the tombstone that is already there is acknowledged, not rewritten");
}

#[tokio::test]
async fn a_group_with_a_member_that_was_never_revoked_cannot_be_revoked() {
    let (store, _) = local_objects();
    let ctx = Ctx::background();
    let member = UserIdentity { version: 1, updated_at: Timestamp::from_secs_nanos(1_700_000_000, 0), credentials: auth::Credentials { access_key: "reader".into(), ..Default::default() }, ..Default::default() };
    store.save_iam_config(&ctx, &member, &get_user_identity_path("reader", REG_USER), Vec::new()).await.unwrap();
    let path = get_group_info_path("readers");
    let group = GroupInfo { version: 1, members: vec!["reader".into()], updated_at: Timestamp::from_secs_nanos(1_700_000_001, 0), ..Default::default() };
    store.save_iam_config(&ctx, &group, &path, Vec::new()).await.unwrap();

    let error = save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut IamGroupRevocation { require_empty: true, ..Default::default() }).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::GroupNotEmpty), "the member still holds the grant it was given");
}

#[tokio::test]
async fn a_member_that_is_a_tombstone_does_not_keep_the_group() {
    let (store, _) = local_objects();
    let ctx = Ctx::background();
    let removed = UserIdentity { version: 1, deleted: true, updated_at: Timestamp::from_secs_nanos(1_700_000_000, 0), credentials: auth::Credentials { access_key: "reader".into(), ..Default::default() }, ..Default::default() };
    store.save_iam_config(&ctx, &removed, &get_user_identity_path("reader", REG_USER), Vec::new()).await.unwrap();
    let path = get_group_info_path("readers");
    let group = GroupInfo { version: 1, members: vec!["reader".into()], updated_at: Timestamp::from_secs_nanos(1_700_000_001, 0), ..Default::default() };
    store.save_iam_config(&ctx, &group, &path, Vec::new()).await.unwrap();

    save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut IamGroupRevocation { require_empty: true, ..Default::default() }).await.unwrap();

    let mut stored = GroupInfo::default();
    store.load_iam_config(&Ctx::background(), &mut stored, &path).await.unwrap();
    assert!(stored.deleted, "a member that is gone cannot make the group non-empty");
    assert!(stored.members.is_empty());
}

#[tokio::test]
async fn a_grant_older_than_the_revocation_of_its_member_does_not_count() {
    let (store, _) = local_objects();
    let ctx = Ctx::background();
    let revoked_at = Timestamp::from_secs_nanos(1_700_000_005, 0);
    let member = UserIdentity { version: 1, revoked_before: revoked_at.clone(), updated_at: Timestamp::from_secs_nanos(1_700_000_006, 0), credentials: auth::Credentials { access_key: "reader".into(), ..Default::default() }, ..Default::default() };
    store.save_iam_config(&ctx, &member, &get_user_identity_path("reader", REG_USER), Vec::new()).await.unwrap();
    let path = get_group_info_path("readers");
    let group = GroupInfo {
        version: 1,
        members: vec!["reader".into()],
        member_grants: HashMap::from([("reader".to_string(), Timestamp::from_secs_nanos(1_700_000_001, 0))]),
        updated_at: Timestamp::from_secs_nanos(1_700_000_007, 0),
        ..Default::default()
    };
    store.save_iam_config(&ctx, &group, &path, Vec::new()).await.unwrap();

    save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut IamGroupRevocation { require_empty: true, ..Default::default() }).await.unwrap();
    let mut stored = GroupInfo::default();
    store.load_iam_config(&Ctx::background(), &mut stored, &path).await.unwrap();
    assert!(stored.deleted, "the member was revoked after that grant, so the group is empty again");
}

#[tokio::test]
async fn a_grant_newer_than_both_revocations_counts_again() {
    let (store, _) = local_objects();
    let ctx = Ctx::background();
    let member = UserIdentity { version: 1, revoked_before: Timestamp::from_secs_nanos(1_700_000_002, 0), updated_at: Timestamp::from_secs_nanos(1_700_000_003, 0), credentials: auth::Credentials { access_key: "reader".into(), ..Default::default() }, ..Default::default() };
    store.save_iam_config(&ctx, &member, &get_user_identity_path("reader", REG_USER), Vec::new()).await.unwrap();
    let path = get_group_info_path("readers");
    let group = GroupInfo {
        version: 1,
        members: vec!["reader".into()],
        member_grants: HashMap::from([("reader".to_string(), Timestamp::from_secs_nanos(1_700_000_008, 0))]),
        revoked_before: Timestamp::from_secs_nanos(1_700_000_004, 0),
        updated_at: Timestamp::from_secs_nanos(1_700_000_009, 0),
        ..Default::default()
    };
    store.save_iam_config(&ctx, &group, &path, Vec::new()).await.unwrap();

    let error = save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut IamGroupRevocation { require_empty: true, ..Default::default() }).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::GroupNotEmpty), "the member was granted again after both revocations");
}

#[tokio::test]
async fn a_grant_older_than_the_revocation_of_the_group_does_not_count() {
    let (store, _) = local_objects();
    let ctx = Ctx::background();
    let member = UserIdentity { version: 1, updated_at: Timestamp::from_secs_nanos(1_700_000_001, 0), credentials: auth::Credentials { access_key: "reader".into(), ..Default::default() }, ..Default::default() };
    store.save_iam_config(&ctx, &member, &get_user_identity_path("reader", REG_USER), Vec::new()).await.unwrap();
    let path = get_group_info_path("readers");
    let group = GroupInfo {
        version: 1,
        members: vec!["reader".into()],
        member_grants: HashMap::from([("reader".to_string(), Timestamp::from_secs_nanos(1_700_000_002, 0))]),
        revoked_before: Timestamp::from_secs_nanos(1_700_000_006, 0),
        updated_at: Timestamp::from_secs_nanos(1_700_000_007, 0),
        ..Default::default()
    };
    store.save_iam_config(&ctx, &group, &path, Vec::new()).await.unwrap();

    save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut IamGroupRevocation { require_empty: true, ..Default::default() }).await.unwrap();
    let mut stored = GroupInfo::default();
    store.load_iam_config(&Ctx::background(), &mut stored, &path).await.unwrap();
    assert!(stored.deleted, "the group revoked that member itself: nothing is left to protect");
}

#[tokio::test]
async fn a_replicated_service_snapshot_that_already_won_is_only_reloaded() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let won_at = Timestamp::from_secs_nanos(1_700_000_010, 0);
    let path = get_user_identity_path("svc-key", SVC_USER);
    let credentials = auth::Credentials { access_key: "svc-key".into(), parent_user: "reader".into(), ..Default::default() };
    let winner = UserIdentity { version: 3, updated_at: won_at.clone(), credentials: credentials.clone(), ..Default::default() };
    objects.insert(&path, marshal_iam_any(&winner).unwrap(), won_at.clone());

    let mut duplicate = UserIdentity { version: 9, updated_at: won_at.clone(), credentials: credentials.clone(), ..Default::default() };
    save_iam_revision(&store.auth, &with_iam_replication_time(&ctx, won_at.clone()), &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut duplicate).await.unwrap();
    assert_eq!(duplicate.version, 3, "the retry reloads the winner instead of writing its own copy");

    let mut newer = UserIdentity { version: 11, updated_at: won_at.clone(), credentials, ..Default::default() };
    save_iam_revision(&store.auth, &with_iam_replication_time(&ctx, won_at.clone() + Duration::from_secs(5)), &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut newer).await.unwrap();
    let mut stored = UserIdentity::default();
    store.load_iam_config(&Ctx::background(), &mut stored, &path).await.unwrap();
    assert_eq!(stored.version, 11, "a snapshot of a later event does replace it");
}

#[tokio::test]
async fn a_tombstone_of_a_later_event_is_written_over_the_stored_one() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_user_identity_path("reader", REG_USER);
    let removed_at = Timestamp::from_secs_nanos(1_700_000_010, 0);
    let removed = UserIdentity { version: 5, deleted: true, updated_at: removed_at.clone(), ..Default::default() };
    objects.insert(&path, marshal_iam_any(&removed).unwrap(), removed_at.clone());

    let mut again = UserIdentity { version: 9, deleted: true, ..Default::default() };
    save_iam_revision(&store.auth, &with_iam_replication_time(&ctx, removed_at.clone() + Duration::from_secs(5)), &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut again).await.unwrap();

    let mut stored = UserIdentity::default();
    store.load_iam_config(&Ctx::background(), &mut stored, &path).await.unwrap();
    assert!(stored.deleted);
    assert_eq!(stored.updated_at, removed_at + Duration::from_secs(5), "the later deletion carries the record forward");
}

#[tokio::test]
async fn a_mapping_is_lifted_past_the_revocation_of_its_parent_only_when_it_is_older() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let revoked_at = Timestamp::from_secs_nanos(1_700_000_050, 0);
    for name in ["old-reader", "reader"] {
        let parent = get_user_identity_path(name, REG_USER);
        objects.insert(&parent, marshal_iam_any(&UserIdentity { version: 1, revoked_before: revoked_at.clone(), ..Default::default() }).unwrap(), Timestamp::now());
    }

    let older = get_mapped_policy_path("old-reader", REG_USER, false);
    let mut mapping = MappedPolicy { version: 1, policies: "audit".into(), updated_at: Timestamp::from_secs_nanos(1_700_000_010, 0), ..Default::default() };
    save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path: &older, opts: Vec::new() }, &mut mapping).await.unwrap();
    assert_eq!(mapping.updated_at, revoked_at + Duration::from_nanos(1), "an older mapping is lifted just past the revocation");

    let newer = get_mapped_policy_path("reader", REG_USER, false);
    let mut mapping = MappedPolicy { version: 1, policies: "audit".into(), ..Default::default() };
    save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path: &newer, opts: Vec::new() }, &mut mapping).await.unwrap();
    assert!(mapping.updated_at.is_after(&revoked_at), "a mapping of now is newer than a revocation of the past");
    let mut stored = MappedPolicy::default();
    store.load_iam_config(&Ctx::background(), &mut stored, &newer).await.unwrap();
    assert_eq!(stored.policies, "audit");
}
