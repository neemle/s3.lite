//! The heal of a listing over the pools whose drives are all in memory: the names and the versions the
//! administration of a node is handed, the entries it leaves alone, and what the failure of one version
//! does to the run.
use crate::erasure_server_pool::entry_healer::EntryHealer;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use std::sync::{Arc, Mutex};

/// Every version the healing was asked for: the bucket, the name and the version id it was given.
type Healed = Vec<(String, String, String)>;

/// The healing of a version that records the call and answers what `refuse` says about the name.
fn recording(record: Arc<Mutex<Healed>>, refuse: impl Fn(&str) -> Option<Error> + Send + Sync + 'static) -> HealObjectFn {
    Arc::new(move |bucket: String, name: String, version_id: String, _: admin_types::HealScanMode| {
        let (record, refused) = (record.clone(), refuse(&name));
        Box::pin(async move {
            record.lock().unwrap().push((bucket, name.clone(), version_id));
            refused.map_or(Ok(()), Err)
        })
    })
}

/// The healing that succeeds for every version it is handed, recording each call.
fn healing() -> (HealObjectFn, Arc<Mutex<Healed>>) {
    let record = Arc::new(Mutex::new(Vec::new()));
    (recording(record.clone(), |_| None), record)
}

/// The names the healing was handed, in the order it was handed them.
fn names_of(record: &Arc<Mutex<Healed>>) -> Vec<String> {
    record.lock().unwrap().iter().map(|(_, name, _)| name.clone()).collect()
}

/// The version ids the healing was handed for one name.
fn version_ids_of(record: &Arc<Mutex<Healed>>, name: &str) -> Vec<String> {
    record.lock().unwrap().iter().filter(|(_, healed, _)| healed == name).map(|(_, _, version_id)| version_id.clone()).collect()
}

/// The write of one object through the pools layer, as a client of an unversioned bucket does it.
async fn write(pools: &ErasureServerPools, object: &str) -> ObjectInfo {
    let mut body = body_of(WRITABLE_BYTES);
    pools.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, object), &mut body, Default::default()).await.unwrap()
}

/// The write of one version of a name, as a client of a versioned bucket does it.
async fn write_version(pools: &ErasureServerPools, object: &str) -> ObjectInfo {
    let mut body = body_of(WRITABLE_BYTES);
    let options = ObjectOptions { versioned: true, ..Default::default() };
    pools.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, object), &mut body, options).await.unwrap()
}

/// The write of one object into one named pool, as the pools layer does when a pool is given a copy of its own.
async fn write_into_pool(pools: &ErasureServerPools, pool: usize, object: &str) {
    let mut body = body_of(WRITABLE_BYTES);
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, object), &mut body, Default::default()).await.unwrap();
}

/// The options of the administrator who heals one prefix and everything under it.
fn deep() -> admin_types::HealOpts {
    admin_types::HealOpts { recursive: true, ..Default::default() }
}

/// The heal of one bucket through the pools layer, as the administration of a node asks for it.
async fn heal(pools: &ErasureServerPools, prefix: &str, options: admin_types::HealOpts, heal_object: HealObjectFn) -> Result<()> {
    pools.heal_objects(&Ctx::background(), BucketPrefix::new(WRITABLE_BUCKET, prefix), options, heal_object).await
}

/// The heal of one entry, as the listing of a set hands it to the healer of the pools.
async fn heal_entry(pools: &Arc<ErasureServerPools>, bucket: &str, entry: MetaCacheEntry, options: admin_types::HealOpts, heal_object: HealObjectFn) -> Result<()> {
    let healer = EntryHealer { pools: pools.clone(), ctx: Ctx::background(), options, heal_object_fn: heal_object };
    healer.heal(bucket.to_string(), entry, admin_types::HEAL_NORMAL_SCAN).await
}

/// The mark of a pool that is being decommissioned: the pools layer stops writing to it and stops healing it.
fn decommission_a_pool(pools: &ErasureServerPools, index: usize) {
    let mut meta = pools.pool_meta.write();
    meta.dont_save = true;
    while meta.pools.len() <= index {
        meta.pools.push(PoolStatus::default());
    }
    meta.pools[index].decommission = Some(PoolDecommissionInfo::default());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_of_a_bucket_hands_every_name_of_it_to_the_healing() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools, "archive/image.jpg").await;
    write(&pools, "notes.txt").await;
    let (heal_object, record) = healing();
    heal(&pools, "", deep(), heal_object).await.expect("the heal of the whole bucket ends well");
    assert_eq!(names_of(&record), ["archive/image.jpg", "notes.txt"], "the listing of a set walks the whole bucket and heals every name in the order of the names");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_of_a_bucket_that_does_not_descend_hands_no_name_at_all() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools, "notes.txt").await;
    let (heal_object, record) = healing();
    heal(&pools, "", Default::default(), heal_object).await.expect("a heal that finds nothing to heal ends well");
    assert!(names_of(&record).is_empty(), "a heal that does not descend heals the one name its prefix names by itself; an empty prefix names no name");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_of_one_name_hands_that_name_alone() {
    let (pools, _) = writable_pools(1, 4);
    for name in ["archive/image.jpg", "archive/other.jpg", "notes.txt"] {
        write(&pools, name).await;
    }
    let (heal_object, record) = healing();
    heal(&pools, "archive/image.jpg", Default::default(), heal_object).await.expect("the heal of one name ends well");
    assert_eq!(names_of(&record), ["archive/image.jpg"], "the names beside the one that was named are listed but not healed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_of_a_prefix_hands_every_name_under_it() {
    let (pools, _) = writable_pools(1, 4);
    for name in ["archive/image.jpg", "archive/other.jpg", "notes.txt"] {
        write(&pools, name).await;
    }
    let (heal_object, record) = healing();
    heal(&pools, "archive/", deep(), heal_object).await.expect("the heal of one prefix ends well");
    assert_eq!(names_of(&record), ["archive/image.jpg", "archive/other.jpg"], "only the names under the prefix are healed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_of_a_name_in_a_versioned_bucket_hands_every_version_of_it() {
    let (pools, _) = writable_pools(1, 4);
    let (first, second) = (write_version(&pools, "notes.txt").await, write_version(&pools, "notes.txt").await);
    let (heal_object, record) = healing();
    heal(&pools, "notes.txt", deep(), heal_object).await.expect("the heal of a versioned name ends well");
    let (mut got, mut want) = (version_ids_of(&record, "notes.txt"), vec![first.version_id.clone(), second.version_id.clone()]);
    got.sort();
    want.sort();
    assert_eq!(got, want, "the healing of a name is asked for every version the drives hold, and for that name alone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_of_one_pool_asks_that_pool_alone() {
    let (pools, _) = writable_pools(2, 4);
    for pool in 0..2 {
        write_into_pool(&pools, pool, "notes.txt").await;
    }
    let (whole, whole_record) = healing();
    heal(&pools, "", deep(), whole).await.expect("the heal of both pools ends well");
    assert_eq!(names_of(&whole_record), ["notes.txt", "notes.txt"], "every pool holds a copy of the name and heals its own copy");
    let (one_pool, one_record) = healing();
    heal(&pools, "", admin_types::HealOpts { recursive: true, pool: Some(1), ..Default::default() }, one_pool).await.expect("the heal of one pool ends well");
    assert_eq!(names_of(&one_record), ["notes.txt"], "the administrator who names a pool gets that pool alone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_leaves_a_pool_that_is_being_decommissioned_alone() {
    let (pools, _) = writable_pools(2, 4);
    for pool in 0..2 {
        write_into_pool(&pools, pool, "notes.txt").await;
    }
    decommission_a_pool(&pools, 1);
    let (heal_object, record) = healing();
    heal(&pools, "", deep(), heal_object).await.expect("the heal of the live pools ends well");
    assert_eq!(names_of(&record), ["notes.txt"], "the pool that is being decommissioned holds no copy the node still heals");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_of_a_set_the_pools_do_not_have_hands_nothing() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools, "notes.txt").await;
    let (heal_object, record) = healing();
    heal(&pools, "", admin_types::HealOpts { recursive: true, set: Some(1), ..Default::default() }, heal_object).await.expect("the heal of a set that is not there ends well");
    assert!(names_of(&record).is_empty(), "the node has one set per pool, so the second set of a pool is healed by nobody");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_the_healing_cannot_find_is_not_a_failure_of_the_heal() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools, "gone.txt").await;
    write(&pools, "notes.txt").await;
    let record = Arc::new(Mutex::new(Vec::new()));
    let heal_object = recording(record.clone(), |name| match name {
        "gone.txt" => Some(StorageError::FileNotFound.into()),
        "notes.txt" => Some(StorageError::FileVersionNotFound.into()),
        _ => None,
    });
    heal(&pools, "", deep(), heal_object).await.expect("a version that is not there any more does not make the heal of the bucket fail");
    assert_eq!(names_of(&record), ["gone.txt", "notes.txt"], "both names are still asked for, and the run goes on past them");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_failure_of_one_version_ends_the_heal_of_the_bucket_with_a_failure() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools, "notes.txt").await;
    let record = Arc::new(Mutex::new(Vec::new()));
    let heal_object = recording(record.clone(), |name| (name == "notes.txt").then(|| anyhow!("the copies of the version do not agree")));
    let answer = heal(&pools, "", deep(), heal_object).await;
    assert!(answer.is_err(), "a version that cannot be healed cancels the listing, and the heal of the bucket is answered with a failure");
    assert_eq!(names_of(&record), ["notes.txt"], "the name was healed before the run was stopped");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_directory_of_the_listing_is_not_healed() {
    let (pools, _) = writable_pools(1, 4);
    let (heal_object, record) = healing();
    heal_entry(&pools, WRITABLE_BUCKET, MetaCacheEntry { name: "archive/".into(), ..Default::default() }, deep(), heal_object).await.expect("a directory is healed by nobody, and that is not a failure");
    assert!(names_of(&record).is_empty(), "the directory of a listing carries no version of its own");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_of_the_system_bucket_leaves_the_cache_and_the_temporary_names_alone() {
    let (pools, _) = writable_pools(1, 4);
    let system = pools.sys().meta().to_string();
    let (heal_object, record) = healing();
    for name in ["buckets/photos/.metacache/0123", "tmp/a-part/xl.meta", "multipart/b-part", "tmp-old/c-part"] {
        heal_entry(&pools, &system, MetaCacheEntry { name: name.into(), metadata: vec![0xc1], ..Default::default() }, deep(), heal_object.clone()).await.expect("a name the healer skips is not a failure");
    }
    assert!(names_of(&record).is_empty(), "the cache, the temporary and the retired multipart names below the system directory are not objects to heal");
    heal_entry(&pools, &system, MetaCacheEntry { name: "buckets/photos/xl.meta".into(), metadata: vec![0xc1], ..Default::default() }, deep(), heal_object).await.expect("a real name of the system bucket is healed");
    assert_eq!(names_of(&record), ["buckets/photos/xl.meta"], "the skip is limited to those four shapes of name");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_entry_whose_metadata_the_pools_cannot_read_is_healed_as_one_version_without_an_id() {
    let (pools, _) = writable_pools(1, 4);
    let (heal_object, record) = healing();
    heal_entry(&pools, WRITABLE_BUCKET, MetaCacheEntry { name: "notes.txt".into(), metadata: vec![0xc1], ..Default::default() }, deep(), heal_object).await.expect("the healer asks for a name whose metadata it cannot read");
    assert_eq!(record.lock().unwrap().clone(), [(WRITABLE_BUCKET.to_string(), "notes.txt".to_string(), String::new())], "without the metadata the healer knows no version id, so it heals the name as the version with no id");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_of_a_name_with_remove_asks_every_drive_of_the_pool_to_clean_its_abandoned_data() {
    let (pools, drives) = writable_pools(1, 4);
    write(&pools, "notes.txt").await;
    let (heal_object, record) = healing();
    heal(&pools, "", admin_types::HealOpts { recursive: true, remove: true, ..Default::default() }, heal_object).await.expect("the heal of a name with the removal of abandoned data ends well");
    assert_eq!(names_of(&record), ["notes.txt"]);
    let cleaned: usize = drives.iter().map(|drive| drive.abandoned_cleanups.lock().len()).sum();
    assert_eq!(cleaned, 4, "every drive of the pool was asked for the data the metadata of the name no longer refers to");
    assert!(drives.iter().all(|drive| drive.abandoned_cleanups.lock().iter().all(|(bucket, object)| bucket == WRITABLE_BUCKET && object == "notes.txt")), "a drive is asked only for the name that is healed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_of_a_name_with_remove_in_a_dry_run_touches_no_drive() {
    let (pools, drives) = writable_pools(1, 4);
    write(&pools, "notes.txt").await;
    let (heal_object, record) = healing();
    heal(&pools, "", admin_types::HealOpts { recursive: true, remove: true, dry_run: true, ..Default::default() }, heal_object).await.expect("a dry run of the heal ends well");
    assert_eq!(names_of(&record), ["notes.txt"], "a dry run still reports the version it healed");
    let cleaned: usize = drives.iter().map(|drive| drive.abandoned_cleanups.lock().len()).sum();
    assert_eq!(cleaned, 0, "a dry run removes nothing, so no drive is asked to drop data");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_of_a_name_with_remove_whose_caller_is_gone_heals_the_version_and_asks_no_drive_to_drop_data() {
    let (pools, drives) = writable_pools(1, 4);
    write(&pools, "notes.txt").await;
    let entry = drives[0].entry_for(WRITABLE_BUCKET, "notes.txt").expect("the drive of the pool holds the name it was written to");
    let (heal_object, record) = healing();
    let ctx = Ctx::background();
    ctx.cancel();
    let healer = EntryHealer { pools: pools.clone(), ctx, options: admin_types::HealOpts { recursive: true, remove: true, ..Default::default() }, heal_object_fn: heal_object };

    healer.heal(WRITABLE_BUCKET.to_string(), entry, admin_types::HEAL_NORMAL_SCAN).await.expect("a healer whose caller is gone still heals the version of the entry");

    assert_eq!(names_of(&record), ["notes.txt"], "the version of the entry is healed even though the removal of abandoned data was refused");
    let cleaned: usize = drives.iter().map(|drive| drive.abandoned_cleanups.lock().len()).sum();
    assert_eq!(cleaned, 0, "the healer that cannot take the lock of the name never asks a drive to drop data");
}
