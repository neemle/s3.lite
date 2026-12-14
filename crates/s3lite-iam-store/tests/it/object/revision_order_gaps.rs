use s3lite_iam_store::{
    IamExpireIdentity, IamGroupRevocation, IamRevisionError, IamRevisionTarget, StoredIdentityKey, marshal_iam_any,
    save_iam_revision, with_iam_replication_time,
};
use s3lite_types::reloc::iam::{
    GroupInfo, MappedPolicy, REG_USER, STS_USER, SVC_USER, UserIdentity, get_group_info_path, get_mapped_policy_path,
    get_user_identity_path, new_user_identity,
};
use crate::object::{local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_iam_store::internal::auth;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;

// The failure arms of the ordering of one revision-checked write: the reads and the token
// verification it performs, and the cleanup of an expired token it runs. Each of them must
// abort the write rather than store a record the protocol could not order.

// The rejection of a token the store cannot verify is an AuthTokenError of s3lite-rpc-proto, a crate this one
// does not depend on; its Display text is the wire contract, so it is what a caller of this crate can match on.
fn is_a_rejected_token(error: &anyhow::Error) -> bool {
    s3lite_errkit::has_where(error, |cause| cause.to_string() == "Authentication failed, check your access credentials")
}

#[tokio::test]
async fn a_group_write_reports_the_failure_of_the_stored_copy_it_merges() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_group_info_path("readers");
    let stored = GroupInfo { version: 1, members: vec!["reader".to_string()], updated_at: Timestamp::from_secs_nanos(1_700_000_010, 0), ..Default::default() };
    objects.insert(&path, marshal_iam_any(&stored).unwrap(), Timestamp::now());
    objects.fail_read_after(&path, StorageError::FaultyDisk, 1);

    let mut group = GroupInfo { version: 2, members: vec!["writer".to_string()], ..Default::default() };
    let error = save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut group).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
    let mut stored = GroupInfo::default();
    store.load_iam_config(&Ctx::background(), &mut stored, &path).await.unwrap();
    assert_eq!(stored.members, ["reader"], "the merge never happened, so the group is untouched");
}

#[tokio::test]
async fn a_duplicate_service_snapshot_reports_the_failure_of_the_reload_of_its_winner() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let won_at = Timestamp::from_secs_nanos(1_700_000_010, 0);
    let path = get_user_identity_path("svc-key", SVC_USER);
    let credentials = auth::Credentials { access_key: "svc-key".into(), parent_user: "reader".into(), ..Default::default() };
    let winner = UserIdentity { version: 3, updated_at: won_at.clone(), credentials: credentials.clone(), ..Default::default() };
    objects.insert(&path, marshal_iam_any(&winner).unwrap(), won_at.clone());
    objects.fail_read_after(&path, StorageError::FaultyDisk, 1);

    let mut duplicate = UserIdentity { version: 9, updated_at: won_at.clone(), credentials, ..Default::default() };
    let replicated = with_iam_replication_time(&ctx, won_at.clone());
    let error = save_iam_revision(&store.auth, &replicated, &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut duplicate).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
    assert_eq!(duplicate.version, 9, "the caller record is left as it was: no winner was reloaded");
}

#[tokio::test]
async fn a_live_identity_with_a_token_the_store_cannot_read_is_not_stored() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_user_identity_path("session-key", STS_USER);
    let mut claims = serde_json::Map::from_iter([("exp".to_string(), serde_json::json!(2_000_000_000_i64))]);
    let credentials = auth::create_new_credentials_with_metadata("session-key", crate::keys::revision_secret(), &mut claims, crate::keys::foreign_signing_key()).unwrap();
    assert!(credentials.claims.is_empty(), "the caller holds no claims: they must come from the token");
    let mut identity = new_user_identity(credentials);

    let error = save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut identity).await.unwrap_err();

    assert!(is_a_rejected_token(&error), "{error:#}");
    assert!(objects.record(&path).is_none(), "the record was refused, not stored");
}

#[tokio::test]
async fn an_edit_of_a_record_with_a_token_the_store_cannot_read_is_refused() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let path = get_user_identity_path("session-key", STS_USER);
    let mut claims = serde_json::Map::from_iter([("exp".to_string(), serde_json::json!(2_000_000_000_i64))]);
    let credentials = auth::create_new_credentials_with_metadata("session-key", crate::keys::revision_secret(), &mut claims, crate::keys::foreign_signing_key()).unwrap();
    let stored = new_user_identity(credentials);
    objects.insert(&path, marshal_iam_any(&stored).unwrap(), Timestamp::now());

    let error = {
        let mut cache = store.lock().await;
        store.edit_stored_identity(&ctx, &mut cache, StoredIdentityKey::new("session-key", STS_USER), Box::new(|identity: &mut UserIdentity| {
            identity.credentials.description = "edited".to_string();
            Ok(())
        })).await.err().unwrap()
    };

    assert!(is_a_rejected_token(&error), "{error:#}");
    let mut stored = UserIdentity::default();
    store.load_iam_config(&ctx, &mut stored, &path).await.unwrap();
    assert!(stored.credentials.description.is_empty(), "the edit never reached the drive");
}

#[tokio::test]
async fn an_expired_token_cleanup_reports_the_failure_of_its_mapping_delete() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_user_identity_path("expired-token", STS_USER);
    let expired_at = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let removed = UserIdentity { version: 1, deleted: true, updated_at: expired_at.clone(), expires_at: expired_at.clone(), ..Default::default() };
    objects.insert(&path, marshal_iam_any(&removed).unwrap(), expired_at.clone());
    objects.fail_next_delete(&get_mapped_policy_path("expired-token", STS_USER, false), StorageError::FaultyDisk);

    let error = save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut IamExpireIdentity {}).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
    assert!(objects.record(&path).is_some(), "the expired record is kept while its cleanup failed");
}

#[tokio::test]
async fn a_replicated_group_revocation_older_than_the_stored_group_is_refused() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_group_info_path("readers");
    let stored_at = Timestamp::from_secs_nanos(1_700_000_010, 0);
    let stored = GroupInfo {
        version: 1, members: vec!["reader".to_string()],
        updated_at: stored_at.clone(),
        revoked_before: Timestamp::from_secs_nanos(1_700_000_020, 0),
        ..Default::default()
    };
    objects.insert(&path, marshal_iam_any(&stored).unwrap(), stored_at.clone());

    let replicated = with_iam_replication_time(&ctx, Timestamp::from_secs_nanos(1_700_000_005, 0));
    let error = save_iam_revision(&store.auth, &replicated, &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut IamGroupRevocation::default()).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate), "{error:#}");
    let mut stored = GroupInfo::default();
    store.load_iam_config(&Ctx::background(), &mut stored, &path).await.unwrap();
    assert_eq!(stored.members, ["reader"], "the stale revocation left the live group alone");
}

#[tokio::test]
async fn a_mapping_write_reports_the_failure_of_its_parent_revision_read() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_mapped_policy_path("reader", REG_USER, false);
    objects.fail_next_read(&get_user_identity_path("reader", REG_USER), StorageError::FaultyDisk);

    let mut mapping = MappedPolicy { version: 1, policies: "audit".into(), ..Default::default() };
    let error = save_iam_revision(&store.auth, &ctx, &store, IamRevisionTarget { path: &path, opts: Vec::new() }, &mut mapping).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
    assert!(objects.record(&path).is_none(), "the mapping was not stored below an unreadable parent");
}
