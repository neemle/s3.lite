//! Objects the drives of a set do not agree on: a listing of the latest objects keeps the entry as pending and reads the
//! object itself under the listing lock; the answer is the newest copy of any pool, nothing when the object is gone, or the
//! failure of the read; a listing of versions leaves the object out, for no version reaches the quorum.
use crate::fixture::{BUCKET, Cluster, DRIVES, V1, V2, V3};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ListObjectsArgs, ListVersionsArgs};
use s3lite_ports::ports::storage::{DeleteVersionOpts, StoragePath, VersionLoc};
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_types::cmd::{DeleteOptions, InsufficientReadQuorum, ListObjectsInfo, StorageError};
use s3lite_types::reloc::xl_consts::ReadOptions;

const V4: &str = "44444444-4444-4444-8444-444444444444";

/// Every drive of the set of the pool keeps a version of the object of its own: no version reaches the quorum of the set.
async fn give_each_drive_its_own_version(cluster: &Cluster, pool: usize, object: &str) {
    let ctx = Ctx::background();
    let set = cluster.pools().server_pools[pool].sets[0].clone();
    for (index, disk) in (set.get_disks)().into_iter().enumerate() {
        let disk = disk.expect("an online drive");
        let path = StoragePath::new(BUCKET, object);
        let location = VersionLoc { origvolume: String::new(), path: path.clone(), version_id: String::new() };
        let shared = disk.read_version(&ctx, location, ReadOptions::default()).await.expect("the copy of the drive");
        let mut own = shared.clone();
        own.version_id = [V1, V2, V3, V4][index].to_string();
        disk.write_metadata(&ctx, String::new(), path.clone(), own).await.expect("the version of the drive");
        disk.delete_version(&ctx, path, shared, DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await.expect("the version the drives shared is gone");
    }
}

/// The set no longer finds the object, whatever the drives list.
fn reads_find_nothing(cluster: &Cluster, pool: usize) {
    for drive in pool * DRIVES..(pool + 1) * DRIVES {
        cluster.faults.inject(Rule { error: StorageError::FileNotFound, ..Rule::failing(Op::ReadXl, drive) });
    }
}

async fn list(cluster: &Cluster) -> anyhow::Result<ListObjectsInfo> {
    cluster.objects().list_objects(&Ctx::background(), ListObjectsArgs { bucket: BUCKET, prefix: "", marker: "", delimiter: "", max_keys: 100 }).await
}

fn listed(page: &ListObjectsInfo) -> Vec<(&str, i64)> {
    page.objects.iter().map(|object| (object.name.as_str(), object.size)).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_a_set_cannot_agree_on_is_listed_with_the_newest_copy_of_the_pools_when_its_set_no_longer_finds_it() {
    let cluster = Cluster::start_unversioned("lg-group-current", 2).await;
    cluster.put_null(0, "plain", 10).await;
    cluster.put_null(1, "obj", 30).await; // 1030 bytes: the copy the other pool holds
    cluster.put_null(0, "obj", 60).await; // 1060 bytes: the copy whose drives disagree
    give_each_drive_its_own_version(&cluster, 0, "obj").await;
    reads_find_nothing(&cluster, 0);

    let page = list(&cluster).await.expect("the listing answers with the copy that is current");
    assert_eq!(listed(&page), [("obj", 1030), ("plain", 1010)], "the walk of the first pool is stale: the object is what the other pool holds");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_the_drives_disagree_on_and_no_pool_holds_any_more_is_not_listed() {
    let cluster = Cluster::start_unversioned("lg-group-gone", 1).await;
    cluster.put_null(0, "plain", 10).await;
    cluster.put_null(0, "obj", 60).await;
    give_each_drive_its_own_version(&cluster, 0, "obj").await;
    reads_find_nothing(&cluster, 0);

    let page = list(&cluster).await.expect("an object that is gone is not an error");
    assert_eq!(listed(&page), [("plain", 1010)]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_the_drives_disagree_on_cannot_be_read_with_a_quorum_and_fails_the_listing() {
    let cluster = Cluster::start_unversioned("lg-group-no-quorum", 1).await;
    cluster.put_null(0, "obj", 60).await;
    give_each_drive_its_own_version(&cluster, 0, "obj").await;

    let failure = list(&cluster).await.err().expect("the listing fails");
    assert!(s3lite_errkit::find::<_, InsufficientReadQuorum>(&failure).is_some(), "no copy of the object reaches the read quorum: {failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listing_of_versions_leaves_out_an_object_no_version_of_which_reaches_the_quorum() {
    let cluster = Cluster::start("lg-group-versions", 1).await;
    cluster.put_version(0, "plain", V1, 10).await;
    cluster.put_version(0, "obj", V1, 60).await;
    give_each_drive_its_own_version(&cluster, 0, "obj").await;

    let versions = cluster.objects().list_object_versions(&Ctx::background(), ListVersionsArgs { bucket: BUCKET, prefix: "", marker: "", version_marker: "", delimiter: "", max_keys: 100 }).await.expect("versions");
    let names: Vec<&str> = versions.objects.iter().map(|object| object.name.as_str()).collect();
    assert_eq!(names, ["plain"], "the versions of the drives are not the versions of the object");
}
