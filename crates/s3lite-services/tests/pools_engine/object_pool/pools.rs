//! Objects over several erasure sets and several pools: placement, reads from the pool that holds the object, listings that
//! merge the pools, batch deletes that group by set.
use super::fixture::{PoolShape, TestServer};
use s3lite_ports::cmd::object_api_interface::{DeleteBucketOptions, MakeBucketOptions, ObjectOptions};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::{ListObjectsArgs, ListVersionsArgs, ObjectLayer};
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{ObjectDeleter, ObjectIO};
use s3lite_service_core::cmd::hub_ports::{ClusterStorageInfo, PoolInventory};
use s3lite_types::cmd::is_err_object_not_found;
use s3lite_types::cmd::bucket_options::BucketOptions;
use s3lite_types::reloc::usage::{ObjectToDelete, ObjectV};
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
use s3lite_ctx::Ctx;
use std::path::Path;

// The pools whose drives hold the xl.meta of the object, by the first drive of each of their sets.
fn holders(server: &TestServer, pool_count: usize, set_count: usize, bucket: &str, object: &str) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    for pool in 0..pool_count {
        for set in 0..set_count {
            if Path::new(server.drive(pool, set, 0)).join(bucket).join(object).join("xl.meta").exists() {
                found.push((pool, set));
            }
        }
    }
    found
}

#[tokio::test(flavor = "multi_thread")]
async fn the_objects_of_a_pool_with_two_sets_spread_over_the_sets_and_a_batch_delete_reaches_all_of_them() {
    let server = TestServer::start_shaped("two-sets", &[PoolShape::new(2, 4)]).await;
    let ctx = Ctx::background();
    server.make_bucket("bucket").await;
    let names: Vec<String> = (0..24).map(|index| format!("object-{index:02}")).collect();
    for (index, name) in names.iter().enumerate() {
        server.put_object("bucket", name, format!("content {index}").as_bytes()).await;
    }
    let sets: std::collections::HashSet<usize> = names.iter().map(|name| holders(&server, 1, 2, "bucket", name)).inspect(|held| assert_eq!(held.len(), 1, "an object lives in one set")).map(|held| held[0].1).collect();
    assert_eq!(sets.len(), 2, "24 objects use both sets");
    for (index, name) in names.iter().enumerate() {
        assert_eq!(server.read_object("bucket", name).await.unwrap(), format!("content {index}").as_bytes());
    }
    let listed = server.objects().list_objects(&ctx, ListObjectsArgs { bucket: "bucket", prefix: "", marker: "", delimiter: "", max_keys: 1000 }).await.unwrap();
    assert_eq!(listed.objects.iter().map(|object| object.name.clone()).collect::<Vec<_>>(), names, "the listing merges the sets in order");

    let doomed: Vec<ObjectToDelete> = names.iter().step_by(2).map(|name| ObjectToDelete { object_v: ObjectV { object_name: name.clone(), ..Default::default() }, ..Default::default() }).chain(std::iter::once(ObjectToDelete { object_v: ObjectV { object_name: "never-written".to_string(), ..Default::default() }, ..Default::default() })).collect();
    let (deleted, errors) = server.objects().delete_objects(&ctx, "bucket", doomed, ObjectOptions::default()).await;
    assert_eq!((deleted.len(), errors.len()), (13, 13));
    assert!(errors[..12].iter().all(Option::is_none), "{errors:?}");
    for (index, name) in names.iter().enumerate() {
        assert_eq!(server.read_object("bucket", name).await.is_ok(), index % 2 == 1, "{name}");
    }

    let drives = server.objects().get_disks(0, 1).unwrap();
    assert_eq!(drives.len(), 4);
    assert!(server.objects().get_disks(0, 2).is_err() && server.objects().get_disks(1, 0).is_err());
    assert_eq!(server.objects().set_drive_counts(), vec![4]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_lives_in_one_pool_stays_there_when_it_is_overwritten_and_is_found_by_every_read() {
    let server = TestServer::start_pools("two-pools", 2).await;
    let ctx = Ctx::background();
    server.make_bucket("bucket").await;
    let names: Vec<String> = (0..16).map(|index| format!("object-{index:02}")).collect();
    let mut placement = Vec::new();
    for name in &names {
        server.put_object("bucket", name, name.as_bytes()).await;
        let held = holders(&server, 2, 1, "bucket", name);
        assert_eq!(held.len(), 1, "{name} lives in one pool");
        placement.push(held[0].0);
    }
    for (name, pool) in names.iter().zip(&placement) {
        server.put_object("bucket", name, format!("again {name}").as_bytes()).await;
        assert_eq!(holders(&server, 2, 1, "bucket", name), vec![(*pool, 0)], "an overwrite stays in the pool of the object");
        assert_eq!(server.read_object("bucket", name).await.unwrap(), format!("again {name}").as_bytes());
        assert_eq!(server.stat_object("bucket", name, ObjectOptions::default()).await.unwrap().size, format!("again {name}").len() as i64);
    }
    let listed = server.objects().list_objects(&ctx, ListObjectsArgs { bucket: "bucket", prefix: "", marker: "", delimiter: "", max_keys: 1000 }).await.unwrap();
    assert_eq!(listed.objects.len(), names.len(), "no object is listed twice");
    let paged = server.objects().list_objects(&ctx, ListObjectsArgs { bucket: "bucket", prefix: "object-0", marker: "object-03", delimiter: "", max_keys: 3 }).await.unwrap();
    assert_eq!(paged.objects.iter().map(|object| object.name.as_str()).collect::<Vec<_>>(), vec!["object-04", "object-05", "object-06"]);
    assert!(paged.is_truncated);

    server.delete_object("bucket", &names[3], ObjectOptions::default()).await.unwrap();
    assert!(server.read_object("bucket", &names[3]).await.is_err());
    assert!(holders(&server, 2, 1, "bucket", &names[3]).is_empty());
    let missing = server.delete_object("bucket", "never-written", ObjectOptions::default()).await.unwrap_err();
    assert!(is_err_object_not_found(&missing), "{missing}");
    assert_eq!(server.objects().set_drive_counts(), vec![4, 4]);
    assert!(server.objects().storage_info(&ctx, false).await.disks.len() >= 8);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_versioned_object_keeps_all_its_versions_in_one_pool() {
    let server = TestServer::start_pools("pool-versions", 2).await;
    let ctx = Ctx::background();
    server.objects().make_bucket(&ctx, "bucket", MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await.unwrap();
    let versioned = || ObjectOptions { versioned: true, ..Default::default() };
    let mut versions = Vec::new();
    for round in 0..4 {
        versions.push(server.put_object_with("bucket", "key", format!("round {round}").as_bytes(), versioned()).await);
    }
    assert_eq!(holders(&server, 2, 1, "bucket", "key").len(), 1);
    let marker = server.delete_object("bucket", "key", versioned()).await.unwrap();
    assert!(marker.delete_marker);
    for (round, version) in versions.iter().enumerate() {
        let options = ObjectOptions { version_id: version.version_id.clone(), versioned: true, ..Default::default() };
        assert_eq!(server.read_object_with("bucket", "key", None, options).await.unwrap(), format!("round {round}").as_bytes());
    }
    let listed = server.objects().list_object_versions(&ctx, ListVersionsArgs { bucket: "bucket", prefix: "", marker: "", version_marker: "", delimiter: "", max_keys: 100 }).await.unwrap();
    assert_eq!(listed.objects.len(), 5);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_is_made_in_every_pool_and_removed_from_all_of_them() {
    let server = TestServer::start_pools("pool-buckets", 2).await;
    let ctx = Ctx::background();
    let objects = server.objects();
    server.make_bucket("bucket").await;
    for pool in 0..2 {
        assert!(Path::new(server.drive(pool, 0, 0)).join("bucket").is_dir(), "pool {pool} has the bucket");
    }
    let info = objects.get_bucket_info(&ctx, "bucket", BucketOptions::default()).await.unwrap();
    assert_eq!(info.name, "bucket");
    assert!(objects.make_bucket(&ctx, "bucket", MakeBucketOptions::default()).await.is_err(), "the bucket exists");
    assert!(objects.make_bucket(&ctx, "Not_A_Bucket", MakeBucketOptions::default()).await.is_err(), "an invalid bucket name is refused");
    objects.delete_bucket(&ctx, "bucket", DeleteBucketOptions::default()).await.unwrap();
    for pool in 0..2 {
        assert!(!Path::new(server.drive(pool, 0, 0)).join("bucket").exists());
    }
    assert!(objects.delete_bucket(&ctx, "bucket", DeleteBucketOptions::default()).await.is_err());
}
