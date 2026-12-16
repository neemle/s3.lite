use super::*;
use s3lite_kernel::domain::kernel::{sysdirs::SysDirs, vendor::Vendor};
use s3lite_types::domain::types::RequestError;
use std::any::Any;

// A name that a write refuses may hold a record that is stored already: every kind of removal can
// take it away, and none of them creates a record that is not there.

const REFUSED: &str = "team/ ../reader";

type Item = Box<dyn Any + Send + Sync>;

/// A store over a volume of the default vendor, built without the process-global vendor profile.
fn isolated_store() -> (IAMObjectStore, Arc<fixture::MemoryObjects>) {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.cells.rt.set_sys_dirs(SysDirs::for_vendor(&Vendor::default())).unwrap();
    let objects = Arc::new(fixture::MemoryObjects::of_default_vendor());
    (new_iam_object_store(Some(objects.clone()), SRV_USERS_SYS_TYPE.to_owned(), AuthCtx::of(app)), objects)
}

async fn save(storage: &IAMObjectStore, path: &str, mut item: Item) -> anyhow::Result<()> {
    let target = IamRevisionTarget { path, opts: Vec::new() };
    save_iam_revision(&storage.auth, &Ctx::background(), storage, target, &mut *item).await
}

async fn refused_when_absent(storage: &IAMObjectStore, path: &str, item: Item, what: &str) {
    let error = save(storage, path, item).await.expect_err(what);
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{what}: {error:#}");
}

/// A user whose credential ran out some time ago.
fn expired_user() -> UserIdentity {
    let updated_at = Timestamp::from_secs_nanos(1_700_000_010, 0);
    let mut identity = UserIdentity { version: 1, updated_at, ..Default::default() };
    identity.credentials.access_key = "reader".into();
    identity.credentials.secret_key = "removal-kinds-test-secret".into();
    identity.credentials.expiration = Timestamp::from_secs_nanos(1_700_000_000, 0);
    identity
}

fn live_group() -> GroupInfo {
    GroupInfo { version: 1, ..Default::default() }
}

fn live_mapping() -> MappedPolicy {
    MappedPolicy { version: 1, ..Default::default() }
}

fn removals_of_a_user() -> Vec<(&'static str, Item)> {
    vec![("user revocation", Box::new(IamUserRevocation::default())), ("expiry", Box::new(IamExpireIdentity {}))]
}

fn removals_of_a_group() -> Vec<(&'static str, Item)> {
    vec![
        ("group revocation", Box::new(IamGroupRevocation::default())),
        ("group tombstone", Box::new(GroupInfo { version: 1, deleted: true, ..Default::default() })),
    ]
}

fn mapping_tombstone() -> Item {
    Box::new(MappedPolicy { version: 1, deleted: true, ..Default::default() })
}

#[tokio::test]
async fn no_kind_of_removal_creates_a_record_of_a_refused_name() {
    let (storage, objects) = isolated_store();
    let user = get_user_identity_path(REFUSED, REG_USER);
    let group = get_group_info_path(REFUSED);
    let mapping = get_mapped_policy_path(REFUSED, REG_USER, false);

    for (what, item) in removals_of_a_user() {
        refused_when_absent(&storage, &user, item, what).await;
    }
    for (what, item) in removals_of_a_group() {
        refused_when_absent(&storage, &group, item, what).await;
    }
    refused_when_absent(&storage, &mapping, mapping_tombstone(), "mapping tombstone").await;

    for path in [&user, &group, &mapping] {
        assert!(objects.record(path).is_none(), "{path}");
    }
}

#[tokio::test]
async fn every_kind_of_removal_makes_a_tombstone_of_a_stored_record_of_a_refused_name() {
    let ctx = Ctx::background();
    let user = get_user_identity_path(REFUSED, REG_USER);
    let group = get_group_info_path(REFUSED);
    let mapping = get_mapped_policy_path(REFUSED, REG_USER, false);

    for (what, item) in removals_of_a_user() {
        let (storage, _objects) = isolated_store();
        storage.save_iam_config(&ctx, &expired_user(), &user, Vec::new()).await.unwrap();
        save(&storage, &user, item).await.expect(what);
        let mut stored = UserIdentity::default();
        storage.load_iam_config(&ctx, &mut stored, &user).await.unwrap();
        assert!(stored.deleted, "{what}: the stored user is a tombstone");
    }
    for (what, item) in removals_of_a_group() {
        let (storage, _objects) = isolated_store();
        storage.save_iam_config(&ctx, &live_group(), &group, Vec::new()).await.unwrap();
        save(&storage, &group, item).await.expect(what);
        let mut stored = GroupInfo::default();
        storage.load_iam_config(&ctx, &mut stored, &group).await.unwrap();
        assert!(stored.deleted, "{what}: the stored group is a tombstone");
    }
    let (storage, _objects) = isolated_store();
    storage.save_iam_config(&ctx, &live_mapping(), &mapping, Vec::new()).await.unwrap();
    save(&storage, &mapping, mapping_tombstone()).await.expect("mapping tombstone");
    let mut stored = MappedPolicy::default();
    storage.load_iam_config(&ctx, &mut stored, &mapping).await.unwrap();
    assert!(stored.deleted, "mapping tombstone: the stored mapping is a tombstone");
}
