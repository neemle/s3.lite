//! Removals in a store that the original server reads too: the record is deleted, its removal is kept aside.
use s3lite_iam_store::IAMEtcdStore;
use s3lite_iam_store::AppState;
use s3lite_iam_store::IAMStoreSys;
use s3lite_types::reloc::iam::{
    GroupInfo, REG_USER, STS_USER, SVC_USER, UserIdentity, get_group_info_path, get_user_identity_path,
};
use crate::etcd::{MemoryKv, etcd_in_app};
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use s3lite_kernel::domain::kernel::{sysdirs::SysDirs, vendor::Vendor};
use s3lite_time::Timestamp;

mod group_cleanup;
mod record_form;
mod stored_claims;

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
    let mut loaded = UserIdentity::default();
    store.load_iam_config(&ctx, &mut loaded, &path).await.unwrap();
    assert!(loaded.deleted, "the record is read as its removal");

    // the original creates the user again
    put(&backend, &path, &identity("doomed"));
    assert_eq!(users(&store).await.len(), 1);

    store.delete_iam_config(&ctx, &path).await.unwrap();
    assert!(!stored(&backend, &path) && !stored(&backend, &kept(&path)));
}

#[tokio::test]
async fn a_record_that_cannot_be_deleted_has_no_removal_noted() {
    let (store, backend) = shared_etcd();
    let path = get_user_identity_path("SVCDOOMED001", SVC_USER);
    put(&backend, &path, &identity("SVCDOOMED001"));
    fail(&backend.delete_failure, &path);
    let removal = removed_identity();
    assert!(store.save_iam_config(&Ctx::background(), &removal, &path, Vec::new()).await.is_err());
    assert!(stored(&backend, &path) && !stored(&backend, &kept(&path)));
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

/// Bytes that are no record and cannot be decrypted.
const UNREADABLE: &[u8] = &[0xff, 0xfe, 0x00, 0x01];

type Failure = Mutex<Option<(Vec<u8>, std::io::ErrorKind)>>;

fn fail(failure: &Failure, path: &str) {
    *failure.lock().unwrap() = Some((format!("tenant/{path}").into_bytes(), std::io::ErrorKind::PermissionDenied));
}

fn put_bytes(backend: &MemoryKv, path: &str, bytes: &[u8]) {
    backend.records.lock().unwrap().insert(format!("tenant/{path}").into_bytes(), bytes.to_vec());
}

fn removed_identity() -> UserIdentity {
    UserIdentity { version: 1, deleted: true, updated_at: Timestamp::now(), ..Default::default() }
}

#[tokio::test]
async fn a_failed_step_of_a_removal_or_a_purge_is_reported() {
    let (store, backend) = shared_etcd();
    let ctx = Ctx::background();
    let path = get_user_identity_path("doomed", REG_USER);
    let removal = removed_identity();

    fail(&backend.write_failure, &kept(&path));
    assert!(store.save_iam_config(&ctx, &removal, &path, Vec::new()).await.is_err());
    fail(&backend.delete_failure, &path);
    assert!(store.save_iam_config(&ctx, &removal, &path, Vec::new()).await.is_err());

    for failing in [path.clone(), kept(&path)] {
        fail(&backend.delete_failure, &failing);
        assert!(store.delete_iam_config(&ctx, &path).await.is_err(), "{failing}");
    }
}

#[tokio::test]
async fn a_failed_step_of_a_repeated_removal_is_reported() {
    let (store, backend) = shared_etcd();
    let ctx = Ctx::background();
    let path = get_user_identity_path("doomed", REG_USER);
    put(&backend, &path, &removed_identity());

    fail(&backend.read_failure, &path);
    assert!(store.finish_kept_removal(&ctx, &path).await.is_err());
    fail(&backend.write_failure, &kept(&path));
    assert!(store.finish_kept_removal(&ctx, &path).await.is_err());
    // the record went, its removal was not noted: the next one starts from a tombstone again
    put(&backend, &path, &removed_identity());
    fail(&backend.delete_failure, &path);
    assert!(store.finish_kept_removal(&ctx, &path).await.is_err());

    let unreadable = get_user_identity_path("garbled", REG_USER);
    put_bytes(&backend, &unreadable, UNREADABLE);
    assert!(store.finish_kept_removal(&ctx, &unreadable).await.is_err());
}

#[tokio::test]
async fn a_record_that_cannot_be_compared_with_its_removal_is_reported() {
    let (store, backend) = shared_etcd();
    let ctx = Ctx::background();
    let path = get_user_identity_path("doomed", REG_USER);
    let record = serde_json::to_vec(&identity("doomed")).unwrap();
    let mut loaded = UserIdentity::default();
    put_bytes(&backend, &path, &record);
    put_bytes(&backend, &kept(&path), &record);

    for failing in [path.clone(), kept(&path)] {
        fail(&backend.read_failure, &failing);
        assert!(store.load_iam_config(&ctx, &mut loaded, &path).await.is_err(), "{failing}");
    }
    fail(&backend.read_failure, "config/iam-removed/users/");
    assert!(store.load_users(&ctx, REG_USER, &mut HashMap::new()).await.is_err());

    for unreadable in [path.clone(), kept(&path)] {
        put_bytes(&backend, &path, &record);
        put_bytes(&backend, &kept(&path), &record);
        put_bytes(&backend, &unreadable, UNREADABLE);
        assert!(store.load_iam_config(&ctx, &mut loaded, &path).await.is_err(), "{unreadable}");
        assert!(store.load_users(&ctx, REG_USER, &mut HashMap::new()).await.is_err(), "{unreadable}");
    }
}

#[tokio::test]
async fn a_group_created_again_is_listed_once_beside_its_removal() {
    let (store, backend) = shared_etcd();
    let group = get_group_info_path("readers");
    put(&backend, &kept(&group), &GroupInfo { version: 1, deleted: true, ..Default::default() });
    put(&backend, &group, &GroupInfo { version: 1, updated_at: Timestamp::now(), ..Default::default() });
    let mut groups = HashMap::new();
    store.load_groups(&Ctx::background(), &mut groups).await.unwrap();
    assert_eq!(groups.len(), 1);
}

fn child(access_key: &str, parent: &str) -> UserIdentity {
    let mut child = identity(access_key);
    child.credentials.parent_user = parent.into();
    child
}

#[tokio::test]
async fn stored_children_are_removed_with_their_parent() {
    let (store, backend) = shared_etcd();
    let ctx = Ctx::background();
    let account = get_user_identity_path("SVCCHILD001", SVC_USER);
    let session = get_user_identity_path("child-token", STS_USER);
    put(&backend, &get_user_identity_path("doomed", REG_USER), &identity("doomed"));
    put(&backend, &account, &child("SVCCHILD001", "doomed"));
    put(&backend, &session, &child("child-token", "doomed"));
    let sys = IAMStoreSys { auth: store.auth, iam_storage_api: Arc::new(store), write_mu: Default::default(), group: None, policy: None };

    fail(&backend.read_failure, "config/iam/service-accounts/");
    assert!(sys.delete_user(&ctx, "doomed", REG_USER).await.is_err(), "the listing failed");
    assert!(!stored(&backend, &session), "the other key space is still cleaned");

    sys.delete_user(&ctx, "doomed", REG_USER).await.unwrap();
    assert!(!stored(&backend, &account) && stored(&backend, &kept(&account)));
}
