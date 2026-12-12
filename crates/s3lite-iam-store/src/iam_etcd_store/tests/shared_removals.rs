//! Removals in a store that the original server reads too: the record is deleted, its removal is kept aside.
use super::*;
use s3lite_kernel::domain::kernel::{sysdirs::SysDirs, vendor::Vendor};
use s3lite_time::Timestamp;

fn shared_etcd() -> (IAMEtcdStore, Arc<MemoryKv>) {
    let app = Box::leak(Box::new(AppState::new()));
    app.cells.rt.set_sys_dirs(SysDirs::for_vendor(&Vendor::new("acme").unwrap())).unwrap();
    etcd_in_app(app)
}

fn stored(backend: &MemoryKv, path: &str) -> bool {
    backend.records.lock().unwrap().contains_key(format!("tenant/{path}").as_bytes())
}

fn put(backend: &MemoryKv, path: &str, item: &impl serde::Serialize) {
    backend.records.lock().unwrap().insert(format!("tenant/{path}").into_bytes(), serde_json::to_vec(item).unwrap());
}

fn kept(path: &str) -> String {
    path.replacen("config/iam/", "config/iam-removed/", 1)
}

fn identity(access_key: &str) -> UserIdentity {
    let mut identity = UserIdentity { version: 1, updated_at: Timestamp::now(), ..Default::default() };
    identity.credentials.access_key = access_key.into();
    identity.credentials.secret_key = "shared-volume-test-secret".into();
    identity
}

async fn users(store: &IAMEtcdStore) -> HashMap<String, UserIdentity> {
    let mut loaded = HashMap::new();
    store.load_users(&Ctx::background(), REG_USER, &mut loaded).await.unwrap();
    loaded
}

#[tokio::test]
async fn a_removal_deletes_the_record_and_is_listed_from_aside() {
    let (store, backend) = shared_etcd();
    let ctx = Ctx::background();
    let path = get_user_identity_path("doomed", REG_USER);
    let group = get_group_info_path("readers");
    put(&backend, &path, &identity("doomed"));
    put(&backend, &group, &GroupInfo { version: 1, ..Default::default() });
    let removal = UserIdentity { version: 1, deleted: true, updated_at: Timestamp::now(), revoked_before: Timestamp::now(), ..Default::default() };
    store.save_iam_config(&ctx, &removal, &path, Vec::new()).await.unwrap();
    let dissolved = GroupInfo { version: 1, deleted: true, updated_at: Timestamp::now(), ..Default::default() };
    store.save_iam_config(&ctx, &dissolved, &group, Vec::new()).await.unwrap();

    assert!(!stored(&backend, &path) && !stored(&backend, &group));
    assert!(stored(&backend, &kept(&path)) && stored(&backend, &kept(&group)));
    assert!(users(&store).await.is_empty());
    let mut groups = HashMap::new();
    store.load_groups(&ctx, &mut groups).await.unwrap();
    assert!(groups.is_empty());

    // an older copy that returns stays removed
    let older = UserIdentity { updated_at: Timestamp::from_secs_nanos(1_700_000_000, 0), ..identity("doomed") };
    put(&backend, &path, &older);
    assert!(users(&store).await.is_empty());

    // the original creates the user again
    put(&backend, &path, &identity("doomed"));
    assert_eq!(users(&store).await.len(), 1);
    assert!(store.revision_index().get(&path).revoked_before.is_equal(&removal.revoked_before));

    store.delete_iam_config(&ctx, &path).await.unwrap();
    assert!(!stored(&backend, &path) && !stored(&backend, &kept(&path)));
}

#[tokio::test]
async fn a_repeated_removal_deletes_the_record_that_is_still_there() {
    let (store, backend) = shared_etcd();
    let ctx = Ctx::background();
    let path = get_user_identity_path("SVCDOOMED001", SVC_USER);
    let tombstone = UserIdentity { version: 1, deleted: true, updated_at: Timestamp::now(), ..Default::default() };
    put(&backend, &path, &tombstone);
    store.finish_kept_removal(&ctx, &path).await.unwrap();
    assert!(!stored(&backend, &path) && stored(&backend, &kept(&path)));

    put(&backend, &path, &identity("SVCDOOMED001"));
    store.finish_kept_removal(&ctx, &path).await.unwrap();
    assert!(stored(&backend, &path), "a newer record is not a removed one");
}
