//! The bulk delete of one bucket: what a single request that names many objects answers for each of
//! them, which names it refuses before a drive is touched, and which pool's answer it keeps.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::prelude::Error;

mod bulk_delete_requests;
mod bulk_delete_pool_order;

pub(super) const FIRST: &[u8] = b"the bytes of the first object";
pub(super) const SECOND: &[u8] = b"the bytes of the second object, which is longer";

/// The options of a caller of a versioned bucket: the flag the S3 layer sets from the bucket metadata.
pub(super) fn versioned() -> ObjectOptions {
    ObjectOptions { versioned: true, ..Default::default() }
}

/// The names of one DELETE request, each with the version it names (empty for the name itself).
pub(super) fn to_delete(names: &[(&str, &str)]) -> Vec<ObjectToDelete> {
    names
        .iter()
        .map(|(name, version_id)| ObjectToDelete {
            object_v: ObjectV { object_name: (*name).to_string(), version_id: (*version_id).to_string() },
            ..Default::default()
        })
        .collect()
}

pub(super) async fn write(pools: &ErasureServerPools, object: &str, bytes: &'static [u8], options: ObjectOptions) -> ObjectInfo {
    let ctx = Ctx::background();
    let mut body = body_of(bytes);
    pools.put_object(&ctx, ObjectRef::new(WRITABLE_BUCKET, object), &mut body, options).await.unwrap()
}

pub(super) async fn delete(pools: &ErasureServerPools, ctx: &Ctx, names: &[(&str, &str)], options: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
    pools.delete_objects(ctx, WRITABLE_BUCKET, to_delete(names), options).await
}

pub(super) async fn info_of(pools: &ErasureServerPools, object: &str, options: ObjectOptions) -> ObjectInfo {
    pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, object, options).await.unwrap()
}

pub(super) async fn read_failure(pools: &ErasureServerPools, object: &str, options: ObjectOptions) -> Error {
    pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, object, options).await.unwrap_err()
}

/// The bucket of the fixture, versioned, with a rule that ages every noncurrent version by a day.
pub(super) fn noncurrent_versions_expire_after_a_day(pools: &ErasureServerPools) {
    let xml = "<LifecycleConfiguration><Rule><ID>age</ID><Status>Enabled</Status><NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration></Rule></LifecycleConfiguration>";
    let created = s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0);
    pools.deps.buckets.bucket_metadata_sys.set(
        WRITABLE_BUCKET,
        BucketMetadata {
            name: WRITABLE_BUCKET.into(),
            created,
            lifecycle_config: Some(std::sync::Arc::new(crate::internal::bucket::lifecycle::Lifecycle::unmarshal_xml_bytes(xml.as_bytes()).expect("a lifecycle document the S3 layer accepts"))),
            versioning_config: Some(std::sync::Arc::new(crate::internal::bucket::versioning::Versioning { status: crate::internal::bucket::versioning::ENABLED.into(), ..Default::default() })),
            ..Default::default()
        },
    );
}
