//! Listing over drives that are damaged on purpose: a cache that vanished between two pages, a bucket missing from a pool,
//! drives that went away, the same object in two pools, and the cleanup of the caches at start.
use crate::server::TestServer;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::object::ListObjectsV2Args;
use anyhow::anyhow;
use s3lite_config::internal::config::drive;
use s3lite_erasure::env::EngineHost;
use s3lite_metacache::host::{DeleteAllSupport, MetacacheHost};
use s3lite_notify::internal::event::target;
use s3lite_pools::{RootMetacacheHost, RootXlStorageHost};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::{AppState, ObjectIO, host, pools};
use s3lite_service_core::cmd::hub_ports::PoolsMaintenance;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::host::XlStorageHost;
use std::time::Duration;

/// The paths below a directory, to the given depth (for the message of a failing test).
fn tree(root: &std::path::Path, depth: usize) -> Vec<String> {
    let mut found = Vec::new();
    if depth == 0 {
        return found;
    }
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        found.push(entry.path().to_string_lossy().to_string());
        found.extend(tree(&entry.path(), depth - 1));
    }
    found
}

fn ctx() -> Ctx {
    Ctx::background()
}

async fn filled(tag: &str, pools: usize) -> TestServer {
    let server = TestServer::start_pools(tag, pools).await;
    server.make_bucket("data").await;
    for key in ["a/1", "a/2", "a/3", "b/1", "c"] {
        server.put_object("data", key, key.as_bytes()).await;
    }
    server
}

/// The token of the third page: the first page lists in place, the second one makes the cache of the listing, which is written in
/// the background; the call returns when the cache is on the first drive.
async fn token_of_a_cached_listing(server: &TestServer) -> String {
    let (_, first) = page(server, &ctx(), 1, "").await.unwrap();
    let (_, second) = page(server, &ctx(), 1, &first).await.unwrap();
    let caches = server.meta_path(0, "buckets/data/.metacache");
    for _ in 0..200 {
        if caches.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(caches.exists(), "the second page cached the listing: {:?}", tree(&server.meta_path(0, "buckets"), 4));
    second
}

async fn page(server: &TestServer, ctx: &Ctx, max_keys: i32, token: &str) -> anyhow::Result<(Vec<String>, String)> {
    let listed = server.objects().list_objects_v2(ctx, ListObjectsV2Args { bucket: "data", prefix: "", continuation_token: token, delimiter: "", max_keys, fetch_owner: false, start_after: "" }).await?;
    Ok((listed.objects.iter().map(|object| object.name.clone()).collect(), listed.next_continuation_token))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_next_page_of_a_listing_whose_cache_vanished_is_listed_in_place() {
    let server = filled("damage-cache", 1).await;
    let token = token_of_a_cached_listing(&server).await;
    for drive in 0..4 {
        let _ = std::fs::remove_dir_all(server.meta_path(drive, "buckets/data/.metacache"));
    }
    // The scan of the cache has finished, so its missing blocks are given up after a few retries and the page is listed again.
    let limited = ctx().with_timeout(Duration::from_secs(8));
    let (names, _) = page(&server, &limited, 2, &token).await.unwrap_or_else(|error| panic!("{error:#}"));
    limited.cancel();
    assert_eq!(names, ["a/3", "b/1"], "the page after the token");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_missing_from_one_drive_of_a_pool_is_still_listed_and_from_two_of_them_it_is_not_found() {
    let server = filled("damage-pool", 2).await;
    let _ = std::fs::remove_dir_all(server.directories[4].join("data"));
    let (entries, _) = page(&server, &ctx(), 100, "").await.unwrap_or_else(|error| panic!("{error:#}"));
    assert_eq!(entries, ["a/1", "a/2", "a/3", "b/1", "c"], "one drive of the second pool lost the bucket");
    let _ = std::fs::remove_dir_all(server.directories[5].join("data"));
    let failure = page(&server, &ctx(), 100, "").await.unwrap_err();
    assert!(failure.to_string().contains("Bucket not found"), "two of the four drives of a pool lost the bucket: {failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listing_survives_the_loss_of_drives_up_to_its_quorum() {
    let server = filled("damage-drives", 1).await;
    let _ = std::fs::remove_dir_all(server.directories[0].join("data"));
    let (entries, _) = page(&server, &ctx(), 100, "").await.unwrap();
    assert_eq!(entries.len(), 5, "three drives still agree: {entries:?}");
    for drive in 1..3 {
        let _ = std::fs::remove_dir_all(server.directories[drive].join("data"));
    }
    assert!(page(&server, &ctx(), 100, "").await.is_err(), "three of four drives lost the bucket");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_caches_of_the_listings_are_moved_to_the_trash_when_a_drive_starts() {
    let server = filled("damage-cleanup", 1).await;
    token_of_a_cached_listing(&server).await;
    let caches = server.meta_path(0, "buckets/data/.metacache");
    std::fs::write(server.meta_path(0, "buckets/stray-file"), b"not a bucket").unwrap();
    let sys_dirs = server.app.cells.rt.sys_dirs();
    let drive = server.directories[0].to_string_lossy().to_string();
    RootXlStorageHost::of(server.app).cleanup_tmp(&drive, &sys_dirs);
    for _ in 0..100 {
        if !caches.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!caches.exists(), "the caches were moved aside");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_host_of_the_listing_cache_reads_the_state_of_the_server() {
    use s3lite_metacache::{DeleteAllSupport, MetacacheHost};
    let server = filled("host", 1).await;
    let host = RootMetacacheHost::of(server.app);
    assert!(host.object_layer_ready());
    assert!(matches!(host.delete_all_support(), DeleteAllSupport::Supported));
    assert_eq!(host.sys_dirs().meta(), server.app.cells.rt.sys_dirs().meta());
    assert!(!host.debug_log());
    assert!(host.bucket_versioning("data").await.is_some());
    let meta = host.bucket_listing_meta(&ctx(), "data").await;
    assert!(meta.lifecycle.is_none() && meta.replication.config.is_none());
    let missing = host.bucket_listing_meta(&ctx(), "no-such-bucket").await;
    assert!(missing.lifecycle.is_none());

    let (_, token) = page(&server, &ctx(), 2, "").await.unwrap();
    assert!(!token.is_empty());
    let caches = server.meta_path(0, "buckets/data/.metacache");
    for _ in 0..100 {
        if caches.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    host.delete_all(&ctx(), server.app.cells.rt.sys_dirs().meta(), "buckets/data/.metacache/").await;
    assert!(!caches.join("anything").exists());

    let idle: &'static AppState = Box::leak(Box::new(AppState::new()));
    let idle_host = RootMetacacheHost::of(idle);
    assert!(!idle_host.object_layer_ready());
    assert!(matches!(idle_host.delete_all_support(), DeleteAllSupport::NoObjectLayer));
    idle_host.delete_all(&ctx(), "bucket", "prefix/").await;
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_that_two_pools_hold_is_listed_once_with_the_newest_copy() {
    let server = TestServer::start_pools("damage-twice", 2).await;
    server.make_bucket("data").await;
    server.put_object("data", "twice", b"the old copy").await;
    server.put_object("data", "once", b"only here").await;
    let holder = (0..8).find(|drive| server.directories[*drive].join("data/twice").exists()).expect("a drive that holds the object");
    let (first, second) = if holder < 4 { (0, 4) } else { (4, 0) };
    for drive in 0..4 {
        copy_tree(&server.directories[first + drive].join("data/twice"), &server.directories[second + drive].join("data/twice"));
    }
    server.put_object("data", "twice", b"the newer copy, longer").await;

    let listed = server.objects().list_objects_v2(&ctx(), ListObjectsV2Args { bucket: "data", prefix: "", continuation_token: "", delimiter: "", max_keys: 100, fetch_owner: false, start_after: "" }).await.unwrap();
    let names: Vec<&str> = listed.objects.iter().map(|object| object.name.as_str()).collect();
    assert_eq!(names, ["once", "twice"], "the object of two pools appears once");
    assert_eq!(listed.objects[1].size, "the newer copy, longer".len() as i64, "with the newest copy");
}
