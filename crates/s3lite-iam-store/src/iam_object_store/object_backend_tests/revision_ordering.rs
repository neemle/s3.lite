use super::*;
use anyhow::Result;
use std::any::Any;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

// A store that is neither the object nor the etcd backend: the revision protocol has no
// distributed lock to take for it. Counting the identity reads also lets the second read of
// a path - the one the write itself makes - fail while the read of the stored revision wins.
struct UnlockedStore {
    inner: IAMObjectStore,
    reads: AtomicUsize,
    fail_after_reads: usize,
}

#[async_trait::async_trait]
impl IAMStorageAPI for UnlockedStore {
    fn as_any(&self) -> &dyn Any { self }
    fn cache_lock(&self) -> &Arc<parking_lot::RwLock<IamCache>> { &self.inner.iam_cache }
    fn get_users_sys_type(&self) -> UsersSysType { self.inner.get_users_sys_type() }
    async fn load_policy_doc(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>) -> Result<()> { self.inner.load_policy_doc(ctx, policy, map).await }
    async fn load_policy_doc_with_retry(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>, retries: i64) -> Result<()> { self.inner.load_policy_doc_with_retry(ctx, policy, map, retries).await }
    async fn load_policy_docs(&self, ctx: &Ctx, map: &mut HashMap<String, PolicyDoc>) -> Result<()> { self.inner.load_policy_docs(ctx, map).await }
    async fn load_user(&self, ctx: &Ctx, user: &str, user_type: IAMUserType, map: &mut HashMap<String, UserIdentity>) -> Result<()> { self.inner.load_user(ctx, user, user_type, map).await }
    async fn load_secret_key(&self, ctx: &Ctx, user: &str, user_type: IAMUserType) -> Result<String> { self.inner.load_secret_key(ctx, user, user_type).await }
    async fn load_users(&self, ctx: &Ctx, user_type: IAMUserType, map: &mut HashMap<String, UserIdentity>) -> Result<()> { self.inner.load_users(ctx, user_type, map).await }
    async fn load_group(&self, ctx: &Ctx, group: &str, map: &mut HashMap<String, GroupInfo>) -> Result<()> { self.inner.load_group(ctx, group, map).await }
    async fn load_groups(&self, ctx: &Ctx, map: &mut HashMap<String, GroupInfo>) -> Result<()> { self.inner.load_groups(ctx, map).await }
    async fn load_mapped_policy(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap) -> Result<()> { self.inner.load_mapped_policy(ctx, key, mapping).await }
    async fn load_mapped_policy_with_retry(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap, retries: i64) -> Result<()> { self.inner.load_mapped_policy_with_retry(ctx, key, mapping, retries).await }
    async fn load_mapped_policies(&self, ctx: &Ctx, user_type: IAMUserType, is_group: bool, mapping: &MappedPolicyMap) -> Result<()> { self.inner.load_mapped_policies(ctx, user_type, is_group, mapping).await }
    async fn save_iam_config(&self, ctx: &Ctx, item: &(dyn Any + Send + Sync), path: &str, opts: Vec<Options>) -> Result<()> { self.inner.save_iam_config(ctx, item, path, opts).await }
    async fn load_iam_config(&self, ctx: &Ctx, item: &mut (dyn Any + Send + Sync), path: &str) -> Result<()> {
        let seen = self.reads.fetch_add(1, Ordering::SeqCst) + 1;
        if seen > self.fail_after_reads {
            return Err(anyhow::Error::new(StorageError::FaultyDisk));
        }
        self.inner.load_iam_config(ctx, item, path).await
    }
    async fn delete_iam_config(&self, ctx: &Ctx, path: &str) -> Result<()> { self.inner.delete_iam_config(ctx, path).await }
    fn revision_index(&self) -> Arc<IamRevisionIndex> { self.inner.index.clone() }
}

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
    let mut create = IamIdentityCreate { user_identity: new_user_identity(auth::create_credentials("dup-key", "unit-test-svc-secret").unwrap()) };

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