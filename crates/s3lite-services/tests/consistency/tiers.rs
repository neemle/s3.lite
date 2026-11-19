//! Copies of a transitioned version in several pools: the object in the warm tier is owned by its last copy, so a copy
//! that shares it with another copy must not leave a free version behind for the removal of the tier object.
use crate::fixture::{BUCKET, Cluster, DRIVES, V1, V2, delete_of, expire_noncurrent_after_a_day};
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ExpirationOptions, ObjectOptions, TransitionOptions};
use s3lite_services::cmd::{RemoteVersionID, WarmBackend, WarmBackendGetOpts};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::usage::{ObjectToDelete, ObjectV};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::AsyncRead;

const TIER: &str = "COLD";

/// A warm tier in memory.
#[derive(Default)]
struct MemoryTier {
    objects: parking_lot::Mutex<HashMap<String, Vec<u8>>>,
}

#[async_trait]
impl WarmBackend for MemoryTier {
    async fn put(&self, object: &str, reader: Box<dyn AsyncRead + Unpin + Send>, length: i64) -> anyhow::Result<RemoteVersionID> {
        self.put_with_meta(object, reader, length, HashMap::new()).await
    }

    async fn put_with_meta(&self, object: &str, mut reader: Box<dyn AsyncRead + Unpin + Send>, _length: i64, _metadata: HashMap<String, String>) -> anyhow::Result<RemoteVersionID> {
        let mut body = Vec::new();
        tokio::io::AsyncReadExt::read_to_end(&mut reader, &mut body).await?;
        self.objects.lock().insert(object.to_string(), body);
        Ok(RemoteVersionID(String::new()))
    }

    async fn get_value(&self, object: &str, _version: RemoteVersionID, _options: WarmBackendGetOpts) -> anyhow::Result<Box<dyn AsyncRead + Unpin + Send>> {
        let Some(body) = self.objects.lock().get(object).cloned() else { return Err(s3lite_types::cmd::ObjectNotFound::default().into()) };
        Ok(Box::new(std::io::Cursor::new(body)))
    }

    async fn remove_entries(&self, object: &str, _version: RemoteVersionID) -> anyhow::Result<()> {
        self.objects.lock().remove(object);
        Ok(())
    }

    async fn in_use(&self) -> anyhow::Result<bool> {
        Ok(!self.objects.lock().is_empty())
    }
}

pub(crate) fn register_tier(cluster: &Cluster) {
    let driver: Arc<dyn WarmBackend> = Arc::new(MemoryTier::default());
    cluster.server.app.tiers.tier_config_mgr.read().clone().expect("tier manager").drivercache.write().insert(TIER.to_string(), driver);
}

/// Moves the copy of the version in one pool to the tier, as an object of its own there.
pub(crate) async fn transition_in(cluster: &Cluster, pool: usize, object: &str, written: &ObjectInfo) {
    let options = ObjectOptions {
        version_id: written.version_id.clone(),
        versioned: true,
        m_time: written.mod_time,
        transition: TransitionOptions { tier: TIER.to_string(), e_tag: written.e_tag.clone(), ..Default::default() },
        ..Default::default()
    };
    cluster.pools().server_pools[pool].transition_object(&Ctx::background(), BUCKET, object, options).await.expect("transition");
    assert_eq!(cluster.get_in(pool, object, &written.version_id).await.expect("copy").transitioned_object.status, "complete");
}

fn copy_tree(source: &std::path::Path, destination: &std::path::Path) {
    std::fs::create_dir_all(destination).expect("directory");
    for entry in std::fs::read_dir(source).expect("source") {
        let entry = entry.expect("entry");
        let target = destination.join(entry.file_name());
        if entry.file_type().expect("type").is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("copy");
        }
    }
}

/// A second copy of the object in another pool: the same entry on the drives of the same positions, so it names the same
/// tier object.
fn duplicate_to(cluster: &Cluster, from: usize, to: usize, object: &str) {
    let paths = cluster.drive_paths();
    for drive in 0..DRIVES {
        copy_tree(&std::path::Path::new(&paths[from * DRIVES + drive]).join(BUCKET).join(object), &std::path::Path::new(&paths[to * DRIVES + drive]).join(BUCKET).join(object));
    }
}

/// A tiered version `o` in pool 0 that pool 1 holds a copy of, naming the same tier object.
async fn shared_copies(tag: &str) -> Cluster {
    let cluster = Cluster::start(tag, 2).await;
    register_tier(&cluster);
    let written = cluster.put_version(0, "o", V1, 300).await;
    transition_in(&cluster, 0, "o", &written).await;
    duplicate_to(&cluster, 0, 1, "o");
    assert_eq!(cluster.get_in(1, "o", V1).await.expect("the copy").transitioned_object.name, cluster.get_in(0, "o", V1).await.expect("copy").transitioned_object.name);
    cluster
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_that_shares_its_tier_object_with_the_newest_copy_leaves_no_free_version() {
    let cluster = shared_copies("cons-tier-shared").await;

    cluster.delete("o", delete_of(V1)).await.expect("the delete");

    assert!(!cluster.holds(0, "o", V1).await && !cluster.holds(1, "o", V1).await);
    assert!(cluster.has_entry(0, "o"), "the last copy of the tier object keeps the free version that frees it");
    assert!(!cluster.has_entry(1, "o"), "a copy that is not the last one owns nothing to free");
}

#[tokio::test(flavor = "multi_thread")]
async fn copies_with_a_tier_object_each_leave_a_free_version_each() {
    let cluster = Cluster::start("cons-tier-own", 2).await;
    register_tier(&cluster);
    let first = cluster.put_version(0, "o", V1, 100).await;
    transition_in(&cluster, 0, "o", &first).await;
    let second = cluster.put_version(1, "o", V1, 300).await;
    transition_in(&cluster, 1, "o", &second).await;

    cluster.delete("o", delete_of(V1)).await.expect("the delete");

    assert!(cluster.has_entry(0, "o") && cluster.has_entry(1, "o"), "each tier object has its free version");
}

#[tokio::test(flavor = "multi_thread")]
async fn of_three_copies_the_last_one_to_share_a_tier_object_keeps_its_free_version() {
    let cluster = Cluster::start("cons-tier-three", 3).await;
    register_tier(&cluster);
    // The first pool has the newest copy and a tier object of its own; the other two share one.
    let own = cluster.put_version(0, "o", V1, 100).await;
    transition_in(&cluster, 0, "o", &own).await;
    let shared = cluster.put_version(1, "o", V1, 300).await;
    transition_in(&cluster, 1, "o", &shared).await;
    duplicate_to(&cluster, 1, 2, "o");

    cluster.delete("o", delete_of(V1)).await.expect("the delete");

    assert!(cluster.has_entry(0, "o"), "the newest copy owns its tier object");
    assert!(!cluster.has_entry(1, "o"), "the second copy shares the tier object with the third");
    assert!(cluster.has_entry(2, "o"), "the third copy is the last owner of the shared tier object");
}

fn tiered_item(object: &str, version_id: &str) -> ObjectToDelete {
    ObjectToDelete { object_v: ObjectV { object_name: object.to_string(), version_id: version_id.to_string() }, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_batch_deletes_tiered_copies_one_after_the_other_and_keeps_the_free_version_of_the_last_owner() {
    let cluster = shared_copies("cons-tier-batch").await;

    let (deleted, errs) = cluster.objects().delete_objects(&Ctx::background(), BUCKET, vec![tiered_item("o", V1), tiered_item("o", V1)], ObjectOptions { versioned: true, ..Default::default() }).await;

    assert!(errs.iter().all(Option::is_none), "a version asked for twice is deleted once, the second time it is gone: {errs:?}");
    assert!(deleted.iter().all(|object| object.found));
    assert!(!cluster.holds(0, "o", V1).await && !cluster.holds(1, "o", V1).await);
    assert!(cluster.has_entry(0, "o") && !cluster.has_entry(1, "o"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_versioning_of_a_prefix_is_asked_for_each_tiered_object_of_a_batch() {
    let cluster = shared_copies("cons-tier-prefix").await;
    let asked: Arc<parking_lot::Mutex<Vec<String>>> = Arc::default();
    let recorder = asked.clone();
    let options = ObjectOptions {
        prefix_enabled_fn: Some(Arc::new(move |name: &str| {
            recorder.lock().push(name.to_string());
            true
        })),
        ..Default::default()
    };

    let (_, errs) = cluster.objects().delete_objects(&Ctx::background(), BUCKET, vec![tiered_item("o", V1)], options).await;

    assert!(errs[0].is_none(), "{errs:?}");
    assert!(asked.lock().iter().any(|name| name == "o"));
    assert!(!cluster.holds(0, "o", V1).await && !cluster.holds(1, "o", V1).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expiry_of_a_tiered_version_in_a_batch_removes_every_copy_and_keeps_the_free_version_of_the_last_owner() {
    let cluster = Cluster::start("cons-tier-expiry-batch", 2).await;
    register_tier(&cluster);
    cluster.set_lifecycle(&expire_noncurrent_after_a_day("expire")).await;
    let old = cluster.put_version(0, "o", V1, 20 * 24 * 3600).await;
    transition_in(&cluster, 0, "o", &old).await;
    duplicate_to(&cluster, 0, 1, "o");
    cluster.put_version(0, "o", V2, 10 * 24 * 3600).await;
    let options = ObjectOptions { versioned: true, expiration: ExpirationOptions { expire: true, ..Default::default() }, ..Default::default() };

    let (_, errs) = cluster.objects().delete_objects(&Ctx::background(), BUCKET, vec![tiered_item("o", V1)], options).await;

    assert!(errs[0].is_none(), "{errs:?}");
    assert!(!cluster.holds(0, "o", V1).await && !cluster.holds(1, "o", V1).await);
    assert!(cluster.holds(0, "o", V2).await, "the current version stays");
    assert!(!cluster.has_entry(1, "o"), "the copy that shares the tier object owns nothing to free");
}
