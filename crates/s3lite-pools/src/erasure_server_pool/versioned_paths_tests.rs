//! The versioned paths of the same in-memory node: what a second write keeps, and what a delete
//! of a name leaves behind when the bucket is versioned.
use super::delete_marker::delete_quorum_missing;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::object::ReadRequest;
use tokio::io::AsyncReadExt;

const FIRST_BYTES: &[u8] = b"the bytes of the first write";
const SECOND_BYTES: &[u8] = b"the bytes of the second write, which is longer";

/// The options of a caller of a versioned bucket: the flag the S3 layer sets from the bucket metadata.
fn versioned() -> ObjectOptions {
    ObjectOptions { versioned: true, ..Default::default() }
}

async fn write(pools: &ErasureServerPools, bytes: &'static [u8]) -> ObjectInfo {
    let ctx = Ctx::background();
    let mut body = body_of(bytes);
    pools.put_object(&ctx, ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, versioned()).await.unwrap()
}

async fn bytes_of(pools: &ErasureServerPools, version_id: &str) -> Vec<u8> {
    let ctx = Ctx::background();
    let options = ObjectOptions { versioned: true, version_id: version_id.to_string(), ..Default::default() };
    let request = ReadRequest { rs: None, headers: http::HeaderMap::new() };
    let mut reader = pools
        .get_object_n_info(&ctx, ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), request, options)
        .await
        .unwrap();
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).await.unwrap();
    reader.close().unwrap();
    bytes
}

#[tokio::test]
async fn every_write_of_a_versioned_bucket_keeps_its_version_and_the_name_answers_the_newest() {
    let (pools, _) = writable_pools(1, 4);
    let first = write(&pools, FIRST_BYTES).await;
    let second = write(&pools, SECOND_BYTES).await;

    assert!(!first.version_id.is_empty(), "a write of a versioned bucket names the version it kept");
    assert!(!second.version_id.is_empty());
    assert_ne!(first.version_id, second.version_id, "the two writes are two versions of one name");
    assert!(second.is_latest, "the newest write is the one the name stands for");

    assert_eq!(bytes_of(&pools, &first.version_id).await, FIRST_BYTES);
    assert_eq!(bytes_of(&pools, &second.version_id).await, SECOND_BYTES);

    let ctx = Ctx::background();
    let named = pools.get_object_info(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, versioned()).await.unwrap();
    assert_eq!(named.version_id, second.version_id);
    assert_eq!(named.size, SECOND_BYTES.len() as i64);
}

#[test]
fn a_set_that_reached_too_few_drives_is_missing_the_delete_quorum() {
    let (pools, _) = writable_pools(1, 4);
    assert!(!delete_quorum_missing(&pools.server_pools[0], WRITABLE_OBJECT), "four healthy drives answer a delete");

    let lost = offline_pools(1, 4);
    assert!(delete_quorum_missing(&lost.server_pools[0], WRITABLE_OBJECT), "a set with no online drive cannot delete");
}
