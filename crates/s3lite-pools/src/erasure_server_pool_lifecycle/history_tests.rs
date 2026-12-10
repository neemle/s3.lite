//! What the drives of one set tell about the history of a name, how the versions of all pools are judged against
//! each other, and the recheck a read makes before it hides the version it read behind an ILM expiry.
use super::super::*;

use super::drive_metas::DriveMetas;
use super::lifecycle_all_pools::LifecycleAllPools;
use super::ErasureObjectsErasureServerPoolLifecycle1;
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::versioning;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;

mod history_drive_counts;

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(secs, 0)
}

const VERSION_A: &str = "11111111-1111-4111-8111-111111111111";

/// The xl.meta of a name whose only version is a delete marker written at `secs`.
fn marker_xl_meta(secs: i64) -> Vec<u8> {
    let mut metadata = XlMetaV2::default();
    metadata.add_version(FileInfo { version_id: VERSION_A.into(), mod_time: at(secs), deleted: true, ..Default::default() }).expect("a delete marker is a version");
    metadata.append_to(Vec::new()).expect("the metadata of a name is written")
}

fn raw(buf: Vec<u8>) -> RawFileInfo {
    RawFileInfo { buf: Some(buf) }
}

fn is_read_quorum(error: &Error) -> bool {
    s3lite_errkit::find::<_, InsufficientReadQuorum>(error).is_some()
}

fn lifecycle_all(versions: &[(&str, lifecycle::Action)]) -> LifecycleAllPools {
    LifecycleAllPools {
        versions: versions.iter().map(|(id, _)| ObjectInfo { bucket: "bkt".into(), name: "obj".into(), version_id: (*id).into(), ..Default::default() }).collect(),
        events: versions.iter().map(|(_, action)| lifecycle::Event { action: *action, ..Default::default() }).collect(),
        err: None,
    }
}

fn reason(result: Result<()>) -> String {
    match result {
        Ok(()) => "applies".to_string(),
        Err(error) if s3lite_errkit::find::<_, LifecycleError>(&error).is_some() => "not applicable".to_string(),
        Err(error) if is_err_object_not_found(&error) => "object not found".to_string(),
        Err(error) if is_err_version_not_found(&error) => "version not found".to_string(),
        Err(error) if is_err_write_quorum(&error) => "write quorum".to_string(),
        Err(error) => format!("other: {error:#}"),
    }
}

fn expiry(version_id: &str, delete_prefix: bool) -> ObjectOptions {
    ObjectOptions { version_id: version_id.into(), delete_prefix, expiration: ExpirationOptions { expire: true, ..Default::default() }, ..Default::default() }
}

/// A set of a node whose four drives answer for the name with the metadata `held` says: the answer of a drive is its
/// first raw read.
fn set_holding(held: impl Fn(usize) -> Vec<u8>) -> Arc<ErasureObjects> {
    let (pools, drives) = writable_pools(1, 4);
    for (index, drive) in drives.iter().enumerate() {
        drive.hold_xl_meta(WRITABLE_BUCKET, WRITABLE_OBJECT, held(index));
    }
    pools.server_pools[0].get_hashed_set(WRITABLE_OBJECT).clone()
}

const AGE_LATEST_AND_NONCURRENT: &str = "<Expiration><Days>1</Days></Expiration>\
    <NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration>";

fn versioned_bucket(pools: &ErasureServerPools, elements: &str) {
    let xml = format!("<LifecycleConfiguration><Rule><ID>age</ID><Status>Enabled</Status>{elements}</Rule></LifecycleConfiguration>");
    pools.deps.buckets.bucket_metadata_sys.set(
        WRITABLE_BUCKET,
        BucketMetadata {
            name: WRITABLE_BUCKET.into(),
            created: at(1_700_000_000),
            lifecycle_config: Some(Arc::new(lifecycle::Lifecycle::unmarshal_xml_bytes(xml.as_bytes()).expect("a lifecycle document the S3 layer accepts"))),
            versioning_config: Some(Arc::new(versioning::Versioning { status: versioning::ENABLED.into(), ..Default::default() })),
            ..Default::default()
        },
    );
}

async fn write_version(pools: &ErasureServerPools, pool: usize, when: Timestamp) -> ObjectInfo {
    let mut body = body_of(WRITABLE_BYTES);
    let options = ObjectOptions { versioned: true, m_time: when, ..Default::default() };
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.expect("a versioned write into a healthy pool")
}

fn read_event(action: lifecycle::Action) -> lifecycle::Event {
    lifecycle::Event { action, ..Default::default() }
}

/// What a read hands back to the S3 layer and how many expiries the node counted as incomplete, by reason.
async fn recheck(pools: &Arc<ErasureServerPools>, info: ObjectInfo, event: lifecycle::Event) -> (ObjectInfo, lifecycle::Event, std::collections::HashMap<String, i64>) {
    let layer: Arc<dyn ObjectLayer> = pools.clone();
    let (info, event) = recheck_read_expiry(pools.deps.app, &Ctx::background(), &layer, info, event).await;
    (info, event, pools.deps.app.ilm.ilm_incomplete.snapshot())
}

fn nothing_counted(counts: &std::collections::HashMap<String, i64>) -> bool {
    counts.values().all(|count| *count == 0)
}
