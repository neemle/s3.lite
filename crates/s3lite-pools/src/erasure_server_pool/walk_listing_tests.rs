//! The walk of a bucket over drives that are all in memory: what the sets of the pools list, the merge that orders
//! their entries, the versions of a name the converter streams, and the errors that end a walk before its last entry.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::*;
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::StorageAPI;
use std::sync::Arc;

mod walk_streams;
mod walk_merge_and_cache;

const DRIVE_CREATED: i64 = 1_600_000_000;

fn at(secs: i64) -> s3lite_time::Timestamp {
    s3lite_time::Timestamp::from_secs_nanos(secs, 0)
}

async fn write(pools: &ErasureServerPools, object: &str, bytes: &[u8]) {
    let ctx = Ctx::background();
    let mut body = body_of(bytes);
    pools.put_object(&ctx, ObjectRef::new(WRITABLE_BUCKET, object), &mut body, ObjectOptions::default()).await.unwrap();
}

async fn write_version(pools: &ErasureServerPools, object: &str, bytes: &[u8]) -> ObjectInfo {
    let ctx = Ctx::background();
    let mut body = body_of(bytes);
    let options = ObjectOptions { versioned: true, ..Default::default() };
    pools.put_object(&ctx, ObjectRef::new(WRITABLE_BUCKET, object), &mut body, options).await.unwrap()
}

async fn three_objects(pools: &ErasureServerPools) {
    for object in ["note.txt", "archive/image.jpg", "archive/report.pdf"] {
        write(pools, object, b"body").await;
    }
}

/// The answer of a walk: whether it started, and every item it streamed before it closed its results.
async fn walked(pools: &ErasureServerPools, bucket: &str, prefix: &str, options: WalkOptions) -> (Result<()>, Vec<ItemOrErr<ObjectInfo>>) {
    let ctx = Ctx::background();
    let (out, mut received) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(100);
    let started = pools.walk(&ctx, BucketPrefix::new(bucket, prefix), out, options).await;
    let streamed = tokio::time::timeout(std::time::Duration::from_secs(20), async move {
        let mut items = Vec::new();
        while let Some(item) = received.recv().await {
            items.push(item);
        }
        items
    })
    .await
    .expect("a walk closes the results of its caller once it ends");
    (started, streamed)
}

/// The names of a walk that answered no error; an item it answered with an error fails the test.
fn names(items: &[ItemOrErr<ObjectInfo>]) -> Vec<String> {
    items
        .iter()
        .map(|item| {
            assert!(item.err.is_none(), "the walk answered an error: {}", item.err.as_ref().unwrap());
            item.item.name.clone()
        })
        .collect()
}

fn version_ids(items: &[ItemOrErr<ObjectInfo>]) -> Vec<String> {
    items.iter().map(|item| item.item.version_id.clone()).collect()
}

/// The messages of the items a walk answered with an error.
fn reported(items: &[ItemOrErr<ObjectInfo>]) -> Vec<String> {
    items.iter().filter_map(|item| item.err.as_ref().map(|err| err.to_string())).collect()
}

/// An entry the drives of a set all list: its xl.meta reads and names one version whose body no reader can decode.
fn undecodable_version_entry() -> MetaCacheEntry {
    let version = XlMetaV2ShallowVersion { header: XlMetaV2VersionHeader { version_id: [7; 16], mod_time: 1_700_000_000_000_000_000, type_: OBJECT_TYPE, ..Default::default() }, meta: b"no version body".to_vec() };
    let record = XlMetaV2 { versions: vec![version], ..Default::default() }.append_to(Vec::new()).expect("a record of one version is a record");
    MetaCacheEntry { name: "undecodable.bin".into(), metadata: record, ..Default::default() }
}

/// The record of the name that the drive of the given disk lists: every drive of a set holds another delete marker of it,
/// so no two drives agree about the name.
fn disputed_entry(disk: usize) -> MetaCacheEntry {
    let digit = disk + 1;
    let mut record = XlMetaV2::default();
    record.add_version(FileInfo { version_id: format!("{digit}{digit}{digit}{digit}{digit}{digit}{digit}{digit}-1111-4111-8111-111111111111"), mod_time: at(1_700_000_000 + disk as i64), deleted: true, ..Default::default() }).expect("a delete marker is a version");
    MetaCacheEntry { name: "disputed.bin".into(), metadata: record.append_to(Vec::new()).expect("a record is a record"), ..Default::default() }
}

/// A node whose drives all list `disputed.bin`, each with a record of its own.
fn disputing_pools() -> (Arc<ErasureServerPools>, Arc<crate::erasure_server_pool::pool_engine_tests::TestEngine>) {
    let (pools, _, engine) = configured_writable_pools_with_engine(1, 4, |_, disk, drive| {
        *drive.initial_walk_entries.lock() = Some(vec![disputed_entry(disk)]);
    });
    (pools, engine)
}
