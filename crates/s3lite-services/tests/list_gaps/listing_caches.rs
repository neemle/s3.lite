//! Listing pages that continue from the marker of the page before: the marker names a listing cache, and a cache that this node
//! does not know, that points to a pool that is not there, whose blocks are broken or that could not be written must not
//! stop the listing: it goes on in place, from the marker.
use crate::fixture::{BUCKET, Cluster, DRIVES};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::ListObjectsArgs;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_types::cmd::ListObjectsInfo;
use std::time::Duration;

const KEYS: [&str; 6] = ["k01", "k02", "k03", "k04", "k05", "k06"];

async fn filled(tag: &str, pools: usize) -> Cluster {
    let cluster = Cluster::start_unversioned(tag, pools).await;
    for key in KEYS {
        cluster.put_null(0, key, 60).await;
    }
    cluster
}

async fn page(cluster: &Cluster, marker: &str, max_keys: i32) -> ListObjectsInfo {
    // a page that hangs fails the test instead of the run
    let request = Ctx::background().with_timeout(Duration::from_secs(40));
    let listed = cluster.objects().list_objects(&request, ListObjectsArgs { bucket: BUCKET, prefix: "", marker, delimiter: "", max_keys }).await;
    request.cancel();
    listed.unwrap_or_else(|error| panic!("the page after {marker:?}: {error:#}"))
}

fn names(page: &ListObjectsInfo) -> Vec<&str> {
    page.objects.iter().map(|object| object.name.as_str()).collect()
}

/// The first two pages of a listing by two keys: the markers of the pages that follow name the listing cache of the second page.
async fn two_pages(cluster: &Cluster) -> String {
    let first = page(cluster, "", 2).await;
    assert_eq!((names(&first), first.is_truncated), (vec!["k01", "k02"], true));
    let second = page(cluster, &first.next_marker, 2).await;
    assert_eq!((names(&second), second.is_truncated), (vec!["k03", "k04"], true));
    assert!(second.next_marker.contains("id:"), "the second page made a listing cache: {}", second.next_marker);
    second.next_marker
}

/// Waits until the condition holds (the caches are written in the background).
async fn eventually(what: &str, mut holds: impl FnMut() -> bool) {
    for _ in 0..400 {
        if holds() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("{what}");
}

fn cache_dirs(cluster: &Cluster, pool: usize) -> Vec<std::path::PathBuf> {
    let meta = cluster.pools().sys().meta().to_string();
    cluster.drive_paths()[pool * DRIVES..(pool + 1) * DRIVES].iter().map(|drive| std::path::Path::new(drive).join(&meta).join("buckets").join(BUCKET).join(".metacache")).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_that_names_a_cache_this_node_does_not_know_goes_on_listing_after_the_marker() {
    let cluster = filled("lg-cache-unknown", 1).await;
    let unknown = "k02[s3lite_cache:v2,id:6b9f2c1e-7a53-4f0e-9a41-0d2c3b4a5f60,p:0,s:0]";
    let rest = page(&cluster, unknown, 100).await;
    assert_eq!((names(&rest), rest.is_truncated), (vec!["k03", "k04", "k05", "k06"], false), "a node that restarted has no memory of the cache the client names");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_that_names_a_pool_or_a_set_that_is_not_there_goes_on_listing_after_the_marker() {
    let cluster = filled("lg-cache-no-pool", 1).await;
    let token = two_pages(&cluster).await;
    for broken in [token.replace("p:0", "p:7"), token.replace("s:0", "s:7")] {
        let rest = page(&cluster, &broken, 2).await;
        assert_eq!(names(&rest), ["k05", "k06"], "{broken}");
    }
    let unreadable = token.replace("p:0", "p:x");
    let restarted = page(&cluster, &unreadable, 2).await;
    assert_eq!(names(&restarted), ["k05", "k06"], "a marker that does not read starts the cache anew, from the marker: {unreadable}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listing_cache_with_broken_blocks_does_not_stop_the_listing() {
    let cluster = filled("lg-cache-broken", 1).await;
    let token = two_pages(&cluster).await;
    let caches = cache_dirs(&cluster, 0);
    eventually("the blocks of the cache were not written", || caches.iter().all(|directory| directory.join(token.split("id:").nth(1).unwrap().split(',').next().unwrap()).join("block-0.s2").exists())).await;
    for directory in &caches {
        for entry in walk_files(directory) {
            let length = std::fs::metadata(&entry).unwrap().len() as usize;
            std::fs::write(&entry, vec![0xA5u8; length]).unwrap();
        }
    }
    let rest = page(&cluster, &token, 2).await;
    assert_eq!(names(&rest), ["k05", "k06"], "the page is read from the drives when the cache cannot be read");
}

fn walk_files(directory: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(directory).into_iter().flatten().flatten() {
        if entry.path().is_dir() {
            files.extend(walk_files(&entry.path()));
        } else {
            files.push(entry.path());
        }
    }
    files
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listing_whose_cache_cannot_be_placed_is_listed_in_place_and_goes_on_with_a_new_cache() {
    for pools in [1, 2] {
        let cluster = filled(&format!("lg-cache-no-room-{pools}"), pools).await;
        let first = page(&cluster, "", 2).await;
        for drive in 0..pools * DRIVES {
            cluster.faults.inject(Rule::failing(Op::DiskInfo, drive).times(1));
        }
        let second = page(&cluster, &first.next_marker, 2).await;
        assert_eq!(names(&second), ["k03", "k04"], "{pools} pools: no pool has room for the cache of the listing");
        let third = page(&cluster, &second.next_marker, 2).await;
        assert_eq!((names(&third), third.is_truncated), (vec!["k05", "k06"], false));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listing_cache_that_failed_to_be_written_is_not_used_by_the_next_page() {
    let cluster = filled("lg-cache-unwritable", 1).await;
    let first = page(&cluster, "", 2).await;
    for drive in 0..DRIVES {
        cluster.faults.inject(Rule::failing(Op::WriteMetadata, drive));
    }
    let second = page(&cluster, &first.next_marker, 2).await;
    assert_eq!(names(&second), ["k03", "k04"], "the page does not depend on the cache that is written behind it");
    // The cache is written behind the page. When the page is made before the write fails its marker names the cache; on a loaded
    // machine the failure comes first and the marker names none (the listing goes on in place): both are right, and the cache is
    // recorded as failed either way.
    let caches = cluster.pools().deps.metacache.clone();
    let mut failed = None;
    for _ in 0..400 {
        let known = caches.get_bucket(&Ctx::background(), BUCKET).await.clone_caches();
        failed = known.values().find(|cache| cache.status == s3lite_metacache::cmd::SCAN_STATE_ERROR).map(|cache| cache.id.clone());
        if failed.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let known = caches.get_bucket(&Ctx::background(), BUCKET).await.clone_caches();
    let id = failed.unwrap_or_else(|| panic!("the failure of the write is recorded in a cache: {:?}", known.values().map(|cache| (cache.id.clone(), cache.status, cache.error.clone())).collect::<Vec<_>>()));
    cluster.faults.clear();

    // the marker that names the failed cache, as the second page gives it when it was made first
    let marker = format!("k04[s3lite_cache:v2,id:{id},p:0,s:0]");
    let third = page(&cluster, &marker, 2).await;
    assert_eq!((names(&third), third.is_truncated), (vec!["k05", "k06"], false), "a cache that failed is left aside");
    if second.next_marker.contains("id:") {
        let next = page(&cluster, &second.next_marker, 2).await;
        assert_eq!((names(&next), next.is_truncated), (vec!["k05", "k06"], false), "the marker of the page names the failed cache");
    }
}
