//! The object paths of a node whose drives are all in memory: what a write leaves behind, what a
//! read answers with, and what a lost quorum refuses.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::object::ReadRequest;
use tokio::io::AsyncReadExt;

async fn write(pools: &ErasureServerPools, bucket: &str, object: &'static str, bytes: &'static [u8]) -> ObjectInfo {
    let ctx = Ctx::background();
    let mut body = body_of(bytes);
    pools.put_object(&ctx, ObjectRef::new(bucket, object), &mut body, ObjectOptions::default()).await.unwrap()
}

async fn read_back(pools: &ErasureServerPools, bucket: &str, object: &str) -> (ObjectInfo, Vec<u8>) {
    let ctx = Ctx::background();
    let info = pools.get_object_info(&ctx, bucket, object, ObjectOptions::default()).await.unwrap();
    let request = ReadRequest { rs: None, headers: http::HeaderMap::new() };
    let mut reader = pools.get_object_n_info(&ctx, ObjectRef::new(bucket, object), request, ObjectOptions::default()).await.unwrap();
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).await.unwrap();
    reader.close().unwrap();
    (info, bytes)
}

#[tokio::test]
async fn a_written_object_is_read_back_with_the_bytes_the_client_sent() {
    let (pools, drives) = writable_pools(1, 4);
    let written = write(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, WRITABLE_BYTES).await;
    assert_eq!(written.name, WRITABLE_OBJECT);
    assert_eq!(written.bucket, WRITABLE_BUCKET);
    assert_eq!(written.size, WRITABLE_BYTES.len() as i64);

    let (info, bytes) = read_back(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT).await;
    assert_eq!(info.name, WRITABLE_OBJECT);
    assert_eq!(info.size, WRITABLE_BYTES.len() as i64);
    assert_eq!(bytes, WRITABLE_BYTES);

    // The shards of one set: every drive of the set holds the metadata of the object it joined.
    let written_drives = drives.iter().filter(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)).count();
    assert_eq!(written_drives, 4, "a set of four healthy drives writes all four shards");
}

#[tokio::test]
async fn a_write_that_reached_too_few_drives_refuses_and_leaves_no_object() {
    let (pools, drives) = writable_pools(1, 4);
    let mut slots: Drives = pools.server_pools[0].sets[0].get_disks().iter().cloned().collect();
    slots[2] = None;
    slots[3] = None;
    let weak = pools_with_drives(pools.deps.clone(), vec![slots]);
    let ctx = Ctx::background();
    let mut body = body_of(WRITABLE_BYTES);
    let error = (&*weak).put_object(&ctx, ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, ObjectOptions::default()).await.unwrap_err();
    assert!(is_err_write_quorum(&error), "{error:#}");

    let missing = pools.get_object_info(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions::default()).await.unwrap_err();
    assert!(is_err_object_not_found(&missing), "{missing:#}");
    assert!(drives.iter().all(|drive| !drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)));
}

#[tokio::test]
async fn a_deleted_object_leaves_no_metadata_on_any_drive() {
    let (pools, drives) = writable_pools(1, 4);
    write(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, WRITABLE_BYTES).await;
    let ctx = Ctx::background();
    (&*pools).delete_object(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions::default()).await.unwrap();

    let gone = pools.get_object_info(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions::default()).await.unwrap_err();
    assert!(is_err_object_not_found(&gone), "{gone:#}");
    assert!(drives.iter().all(|drive| !drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)));
}

#[tokio::test]
async fn a_second_write_of_the_same_name_replaces_what_the_first_wrote() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, WRITABLE_BYTES).await;
    write(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, b"other bytes entirely").await;

    let (info, bytes) = read_back(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT).await;
    assert_eq!(bytes, b"other bytes entirely");
    assert_eq!(info.size, 20);
}
