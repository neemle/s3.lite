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

#[test]
fn the_drives_that_answer_are_counted_by_what_they_hold_and_the_drives_that_do_not_by_what_they_say() {
    let metadata = marker_xl_meta(1_700_000_000);
    let raws = [raw(metadata), raw(Vec::new()), raw(Vec::new()), raw(Vec::new())];
    let errs: Vec<Option<Error>> = vec![None, Some(StorageError::FileNotFound.into()), Some(StorageError::VolumeNotFound.into()), Some(StorageError::DiskNotFound.into())];

    let drives = DriveMetas::collect(&raws, &errs);

    assert_eq!(drives.metas.len(), 1, "one drive answered with a history");
    assert_eq!(drives.meta_versions, [XL_META_VERSION]);
    assert_eq!(drives.meta_v, XL_META_VERSION);
    assert_eq!(drives.unknown, 1, "a drive without the name or the bucket says nothing is held; only the drive that is gone is unknown");
    assert!(!drives.undecodable);
}

#[test]
fn a_drive_whose_metadata_does_not_decode_is_unknown_and_marks_the_history_as_undecodable() {
    let raws = [raw(marker_xl_meta(1_700_000_000)), raw(b"this is not an xl.meta".to_vec()), RawFileInfo { buf: None }];
    let errs: Vec<Option<Error>> = vec![None, None, None];

    let drives = DriveMetas::collect(&raws, &errs);

    assert_eq!(drives.metas.len(), 1, "only the drive that decoded contributes versions");
    assert_eq!(drives.unknown, 2, "a drive that holds garbage and a drive that returned nothing are both unknown");
    assert!(drives.undecodable);
}

#[test]
fn a_history_is_refused_once_half_of_the_drives_are_unknown_and_the_refusal_names_the_versions_that_did_decode() {
    let object = ObjectRef::new("bucket", "object");
    let mut drives = DriveMetas::default();
    assert!(drives.refusal(4, object).is_none(), "no unknown drive: the history is complete, also on one drive");
    drives.unknown = 1;
    assert!(drives.refusal(4, object).is_none(), "fewer unknown drives than half of the set");
    drives.unknown = 2;
    let refusal = drives.refusal(4, object).expect("half of the drives of the set are unknown");
    assert!(is_read_quorum(&refusal), "{refusal:#}");
    assert!(s3lite_errkit::find::<_, UndecodableHistory>(&refusal).is_none(), "the drives that failed did not hold garbage");

    let mut decoded = XlMetaV2::default();
    decoded.load_or_convert(&marker_xl_meta(1_700_000_000)).unwrap();
    drives.metas.push(decoded.versions);
    drives.undecodable = true;
    let refusal = drives.refusal(4, object).expect("still half unknown");
    let undecodable = s3lite_errkit::find::<_, UndecodableHistory>(&refusal).expect("garbage on a drive is named in the refusal");
    assert_eq!(undecodable.ids, [VERSION_A], "the versions the drives that did decode hold");
    assert!(is_read_quorum(&refusal), "and the cause stays the read quorum");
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

#[test]
fn an_expiry_applies_to_the_history_only_when_the_action_ilm_decided_is_the_one_the_expiry_runs() {
    let apply = |all: &LifecycleAllPools, options: ObjectOptions| reason(all.expiry_applies("bkt", "obj", &options));
    let none = lifecycle::NONE_ACTION;

    let purge = lifecycle_all(&[("v2", lifecycle::DELETE_ALL_VERSIONS_ACTION), ("v1", lifecycle::DELETE_VERSION_ACTION)]);
    assert_eq!(apply(&purge, expiry("", true)), "applies", "a purge of all versions follows the delete-all of the latest version");
    assert_eq!(apply(&purge, expiry("", false)), "applies", "so does the delete that hides the latest version");
    assert_eq!(apply(&lifecycle_all(&[("v2", lifecycle::DELETE_ACTION)]), expiry("", false)), "applies");
    assert_eq!(apply(&lifecycle_all(&[("v2", lifecycle::DELETE_ACTION)]), expiry("", true)), "not applicable", "the ordinary delete of the latest version is not a purge");
    assert_eq!(apply(&lifecycle_all(&[("v2", none)]), expiry("", false)), "not applicable", "the rule does not expire the latest version");
    assert_eq!(apply(&lifecycle_all(&[]), expiry("", false)), "object not found", "no pool holds the name");
    assert_eq!(apply(&lifecycle_all(&[]), expiry("", true)), "object not found");

    assert_eq!(apply(&purge, expiry("v1", false)), "applies", "a noncurrent version expires by itself");
    assert_eq!(apply(&purge, expiry("v2", false)), "not applicable", "a version the rule does not delete by itself");
    assert_eq!(apply(&purge, expiry("v9", false)), "version not found", "a version no pool holds is not a refused expiry");
}

#[test]
fn a_history_that_could_not_be_read_is_the_answer_of_the_expiry_with_the_read_quorum_turned_into_a_write_quorum() {
    let failed = |error: Error| LifecycleAllPools { err: Some(s3lite_errkit::Shared::new(error)), ..Default::default() };
    let quorum = to_object_err(anyhow::Error::new(ErasureError::ReadQuorum), &["bkt", "obj"]);
    assert_eq!(reason(failed(quorum).expiry_applies("bkt", "obj", &expiry("", false))), "write quorum", "an expiry deletes, so the missing quorum is the one of a write");
    let refusal = failed(anyhow::Error::new(StorageError::DiskNotFound)).expiry_applies("bkt", "obj", &expiry("", false));
    assert!(s3lite_errkit::has(&refusal.unwrap_err(), &StorageError::DiskNotFound), "any other failure of the read is kept as it is");
}

#[test]
fn the_null_version_is_found_under_its_name_and_the_protection_of_a_missing_version_is_none() {
    let all = lifecycle_all(&[("", lifecycle::DELETE_ACTION), (VERSION_A, lifecycle::DELETE_VERSION_ACTION)]);

    assert_eq!(all.version(NULL_VERSION_ID), Some(0), "a null version has an empty id in the history and is asked for as null");
    assert_eq!(all.version(VERSION_A), Some(1));
    assert_eq!(all.version("v9"), None);
    assert_eq!(all.protection("").mode, "", "a delete of the latest version carries no version id and no protection");
    assert_eq!(all.protection("v9").mode, "", "a version no pool holds has none");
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_versions_of_a_set_are_the_history_its_drives_agree_on() {
    let set = set_holding(|_| marker_xl_meta(1_700_000_000));

    let versions = set.object_versions(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await.expect("every drive holds the same history");

    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0].version_id, VERSION_A);
    assert!(versions[0].deleted && versions[0].is_latest, "the only version of the name is its delete marker");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn drives_that_each_hold_another_revision_of_the_version_tell_no_history_and_the_refusal_names_the_object() {
    let set = set_holding(|index| marker_xl_meta(1_700_000_000 + index as i64));

    let error = set.object_versions(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await.expect_err("no revision is held by the majority");

    assert!(is_read_quorum(&error), "{error:#}");
    assert!(format!("{error}").contains(WRITABLE_OBJECT), "the refusal is the one of the object, not of the set: {error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_set_whose_drives_all_hold_the_same_undecodable_version_refuses_its_history_with_the_object() {
    let mut metadata = XlMetaV2::default();
    metadata.add_version(FileInfo { version_id: VERSION_A.into(), mod_time: at(1_700_000_000), deleted: true, ..Default::default() }).unwrap();
    let mut shallow = metadata.versions[0].clone();
    shallow.meta = vec![0xc1];
    let bytes = XlMetaV2::encode_shallow_versions(vec![shallow]);
    let set = set_holding(|_| bytes.clone());

    let error = set.object_versions(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await.expect_err("the version of every drive cannot be read as a version");

    assert!(format!("{error}").contains(WRITABLE_OBJECT), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_set_whose_drives_all_hold_a_free_version_that_cannot_be_decoded_refuses_its_history() {
    let mut metadata = XlMetaV2::default();
    metadata.add_version(FileInfo { version_id: VERSION_A.into(), mod_time: at(1_700_000_000), deleted: true, ..Default::default() }).unwrap();
    let live = metadata.versions[0].clone();
    // A free version is a record of the tier, which no revision is counted for: the drives agree on it as it is stored.
    let mut free = live.clone();
    free.header.version_id = [7u8; 16];
    free.header.flags = XL_FLAG_FREE_VERSION;
    free.header.mod_time -= 1;
    free.meta = vec![0xc1];
    let bytes = XlMetaV2::encode_shallow_versions(vec![live, free]);
    let set = set_holding(|_| bytes.clone());

    let error = set.object_versions(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await.expect_err("the free version of every drive cannot be read as a version");

    assert!(!is_read_quorum(&error) && format!("{error}").contains("decode"), "the drives agree on the history; the failure is the version nobody can decode: {error:#}");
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_whose_expiry_needs_no_other_pool_keeps_what_it_read_without_asking_the_pools() {
    let (pools, _) = writable_pools(2, 4);
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    let older = write_version(&pools, 0, at(1_700_000_000)).await;

    // the event is not a delete
    let (info, event, counts) = recheck(&pools, older.clone(), read_event(lifecycle::NONE_ACTION)).await;
    assert_eq!((info.version_id.as_str(), event.action), (older.version_id.as_str(), lifecycle::NONE_ACTION));
    assert!(nothing_counted(&counts));

    // the delete of a restored copy is decided by the restore date alone
    let (_, event, counts) = recheck(&pools, older.clone(), read_event(lifecycle::DELETE_RESTORED_ACTION)).await;
    assert_eq!(event.action, lifecycle::DELETE_RESTORED_ACTION);
    assert!(nothing_counted(&counts));

    // a node with one pool has no other pool whose versions could change the decision
    let (single, _) = writable_pools(1, 4);
    versioned_bucket(&single, AGE_LATEST_AND_NONCURRENT);
    let only = write_version(&single, 0, at(1_700_000_000)).await;
    let (_, event, counts) = recheck(&single, only, read_event(lifecycle::DELETE_VERSION_ACTION)).await;
    assert_eq!(event.action, lifecycle::DELETE_VERSION_ACTION);
    assert!(nothing_counted(&counts));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_whose_expiry_the_versions_of_all_pools_support_gets_the_version_and_the_event_of_that_history() {
    let (pools, _) = writable_pools(2, 4);
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    write_version(&pools, 0, at(1_700_000_100)).await;
    let older = write_version(&pools, 1, at(1_700_000_000)).await;

    let (info, event, counts) = recheck(&pools, older.clone(), read_event(lifecycle::DELETE_VERSION_ACTION)).await;

    assert_eq!(info.version_id, older.version_id, "the version the history expires is the version that was read");
    assert_eq!(event.action, lifecycle::DELETE_VERSION_ACTION);
    assert_eq!(event.rule_id, "age", "the event is the one the evaluator made on the versions of all pools");
    assert!(nothing_counted(&counts), "an expiry that goes on is not an incomplete one");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_whose_version_the_rule_does_not_expire_with_the_other_pools_is_kept_and_counted_as_not_applicable() {
    let (pools, _) = writable_pools(2, 4);
    // the rule ages a version by a day, and this one is written now
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    let fresh = write_version(&pools, 0, Timestamp::now()).await;

    let (info, event, counts) = recheck(&pools, fresh.clone(), read_event(lifecycle::DELETE_VERSION_ACTION)).await;

    assert_eq!(info.version_id, fresh.version_id, "the read is answered as it was read");
    assert_eq!(event.action, lifecycle::NONE_ACTION, "and nothing is queued for expiry");
    assert_eq!(counts["not_applicable"], 1);

    // a version no pool holds anymore is the same: the rule has nothing to expire
    let gone = ObjectInfo { version_id: "22222222-2222-4222-8222-222222222222".into(), ..fresh };
    let (_, event, counts) = recheck(&pools, gone, read_event(lifecycle::DELETE_VERSION_ACTION)).await;
    assert_eq!(event.action, lifecycle::NONE_ACTION);
    assert_eq!(counts["not_applicable"], 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_whose_history_cannot_be_told_is_kept_and_counted_by_the_reason_of_the_failure() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, disk, drive: &mut TestDrive| {
        if pool == 0 && disk < 2 {
            drive.raw_read_failure = Some((WRITABLE_OBJECT.into(), StorageError::DiskNotFound));
        }
    });
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    let older = write_version(&pools, 1, at(1_700_000_000)).await;

    let (info, event, counts) = recheck(&pools, older.clone(), read_event(lifecycle::DELETE_VERSION_ACTION)).await;

    assert_eq!(info.version_id, older.version_id);
    assert_eq!(event.action, lifecycle::NONE_ACTION, "an expiry on a history that is not known is not queued");
    assert_eq!(counts["history_unavailable"], 1);
}
