//! What a data movement asks of the drives of its source set before it lets a version go: how one drive proves that a
//! version is absent, how many drives must answer, and the lock the check of a whole pool is made under.
use super::super::*;
use super::drive_reading::DriveReading;
use super::drive_version_reader::DriveVersionReader;
use super::erasure_objects_erasure_server_pool_migration1::ErasureObjectsErasureServerPoolMigration1;
use super::MovedVersions;
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

const VERSION: &str = "11111111-1111-4111-8111-111111111111";

fn is_read_quorum(error: &Error) -> bool {
    s3lite_errkit::find::<_, InsufficientReadQuorum>(error).is_some()
}

fn drive(configure: impl Fn(&mut TestDrive)) -> Arc<dyn StorageAPI> {
    let mut drive = TestDrive::new("/data/pool-0/disk-0");
    drive.seed_volumes(&[VolInfo { name: WRITABLE_BUCKET.into(), ..Default::default() }]);
    configure(&mut drive);
    Arc::new(drive)
}

async fn reading(disk: &Arc<dyn StorageAPI>) -> DriveReading {
    DriveVersionReader { ctx: &Ctx::background(), object: ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), disk }.read().await
}

fn raw_read_refused(error: StorageError) -> impl Fn(&mut TestDrive) {
    move |drive| drive.raw_read_failure = Some((WRITABLE_OBJECT.into(), error))
}

fn failed_with(reading: DriveReading, expected: StorageError) -> bool {
    matches!(reading, DriveReading::Failed(error) if s3lite_errkit::has(&error, &expected))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_is_gone_is_offline_and_a_drive_without_the_bucket_proves_that_nothing_is_held() {
    assert!(matches!(reading(&drive(raw_read_refused(StorageError::DiskNotFound))).await, DriveReading::Offline));
    assert!(matches!(reading(&drive(raw_read_refused(StorageError::VolumeNotFound))).await, DriveReading::Readable(versions) if versions.is_empty()));
    assert!(failed_with(reading(&drive(raw_read_refused(StorageError::FileCorrupt))).await, StorageError::FileCorrupt), "any other refusal is not a proof");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_says_the_file_is_missing_is_asked_to_list_the_directory_before_that_counts_as_absence() {
    // nothing is on the drive, and the listing agrees
    assert!(matches!(reading(&drive(raw_read_refused(StorageError::FileNotFound))).await, DriveReading::Readable(versions) if versions.is_empty()));
    // the directory of the object is gone with the bucket
    let no_bucket = |drive: &mut TestDrive| {
        raw_read_refused(StorageError::FileNotFound)(drive);
        drive.failure = Some(StorageError::VolumeNotFound);
    };
    assert!(matches!(reading(&drive(no_bucket)).await, DriveReading::Readable(versions) if versions.is_empty()));
    // the listing finds the drive gone
    let gone = |drive: &mut TestDrive| {
        raw_read_refused(StorageError::FileNotFound)(drive);
        drive.failure = Some(StorageError::DiskNotFound);
    };
    assert!(matches!(reading(&drive(gone)).await, DriveReading::Offline));
    // the listing fails for another reason
    let denied = |drive: &mut TestDrive| {
        raw_read_refused(StorageError::FileNotFound)(drive);
        drive.failure = Some(StorageError::FileCorrupt);
    };
    assert!(failed_with(reading(&drive(denied)).await, StorageError::FileCorrupt));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_denies_the_file_but_lists_its_metadata_is_not_a_proof_of_absence() {
    let (pools, drives) = writable_pools(1, 4);
    let mut body = body_of(WRITABLE_BYTES);
    pools.server_pools[0].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, Default::default()).await.unwrap();
    let held: Arc<dyn StorageAPI> = drives[0].clone();
    assert!(matches!(&reading(&held).await, DriveReading::Readable(versions) if versions.len() == 1), "a drive that holds the object reads it");

    let corrupt = drive(|drive| {
        drive.raw_read_failure = Some((WRITABLE_OBJECT.into(), StorageError::FileNotFound));
        drive.hold_xl_meta(WRITABLE_BUCKET, WRITABLE_OBJECT, b"not a metadata file".to_vec());
    });
    assert!(failed_with(reading(&corrupt).await, StorageError::FileCorrupt), "a file that is listed and cannot be read is corrupt, not absent");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_denies_the_file_but_lists_the_metadata_file_of_an_older_release_is_not_a_proof_of_absence() {
    let legacy = drive(|drive| {
        drive.raw_read_failure = Some((WRITABLE_OBJECT.into(), StorageError::FileNotFound));
        drive.hold_plain_file(WRITABLE_BUCKET, WRITABLE_OBJECT, "part.1", b"the bytes of a part".to_vec());
        drive.hold_plain_file(WRITABLE_BUCKET, WRITABLE_OBJECT, "xl.json", b"{}".to_vec());
    });

    assert!(failed_with(reading(&legacy).await, StorageError::FileCorrupt), "a legacy metadata file that is listed and cannot be read is corrupt, not absent");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_metadata_a_drive_answers_is_decoded_into_its_versions_and_garbage_is_a_failure() {
    let garbage = drive(|drive| drive.hold_xl_meta(WRITABLE_BUCKET, WRITABLE_OBJECT, b"this is not an xl.meta".to_vec()));
    assert!(matches!(reading(&garbage).await, DriveReading::Failed(_)), "metadata that does not decode is no proof");
}

fn set_of(set_drive_count: usize, default_parity_count: usize, drives: Vec<Option<Arc<dyn StorageAPI>>>) -> ErasureObjects {
    ErasureObjects {
        set_drive_count,
        default_parity_count,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new(move || drives.clone()),
        get_lockers: Arc::new(|| (Vec::new(), String::new())),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: ObjectLayerDeps::standalone(),
    }
}

#[test]
fn the_drives_a_movement_must_find_online_are_those_every_committed_write_quorum_intersects() {
    let set = set_of(4, 2, Vec::new());
    assert_eq!(set.migration_read_quorum(4), 2, "the read quorum of the set");
    assert_eq!(set.migration_read_quorum(3), 3, "a set whose geometry differs from the drives given tolerates no outage");
    assert_eq!(set_of(0, 2, Vec::new()).migration_read_quorum(4), 4, "an unknown geometry tolerates no outage");
    assert_eq!(set_of(4, 3, Vec::new()).migration_read_quorum(4), 4, "a parity above half of the set is no geometry the quorum can be taken from");
}

#[test]
fn a_set_without_drive_slots_cannot_be_checked_and_the_refusal_names_the_object() {
    let error = set_of(4, 2, Vec::new()).drives_to_check(ObjectRef::new("bucket", "object")).err().expect("no slot, no proof");
    assert!(is_read_quorum(&error), "{error:#}");
    assert!(format!("{error}").contains("object"), "{error}");

    let drives: Vec<Option<Arc<dyn StorageAPI>>> = vec![None, None, None, None];
    let (slots, quorum) = set_of(4, 2, drives).drives_to_check(ObjectRef::new("bucket", "object")).expect("four slots");
    assert_eq!((slots.len(), quorum), (4, 2));
}

fn walked(version_id: &str) -> FileInfo {
    FileInfo { version_id: version_id.into(), ..Default::default() }
}

async fn write_versioned(pools: &ErasureServerPools) -> ObjectInfo {
    let mut body = body_of(WRITABLE_BYTES);
    pools.server_pools[0].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, ObjectOptions { versioned: true, ..Default::default() }).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_set_counts_the_versions_of_the_walk_that_none_of_its_online_drives_holds_anymore() {
    let (pools, _) = writable_pools(1, 4);
    let written = write_versioned(&pools).await;
    let set = pools.server_pools[0].get_hashed_set(WRITABLE_OBJECT);
    let object = ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT);

    assert_eq!(set.count_absent_migration_versions(&Ctx::background(), object, &[]).await.unwrap(), 0, "no version, nothing absent");
    assert_eq!(set.count_absent_migration_versions(&Ctx::background(), object, &[walked(&written.version_id)]).await.unwrap(), 0, "every drive still holds the version");
    assert_eq!(set.count_absent_migration_versions(&Ctx::background(), object, &[walked(&written.version_id), walked(VERSION)]).await.unwrap(), 1, "a version no drive holds is absent");

    let ended = Ctx::background().child();
    ended.cancel();
    let error = set.count_absent_migration_versions(&ended, object, &[walked(VERSION)]).await.unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_set_with_too_few_online_drives_proves_nothing_about_the_versions_it_still_holds() {
    let (pools, _) = configured_writable_pools(1, 4, |_, disk, drive| {
        if disk < 3 {
            drive.raw_read_failure = Some((WRITABLE_OBJECT.into(), StorageError::DiskNotFound));
        }
    });
    let written = write_versioned(&pools).await;
    let set = pools.server_pools[0].get_hashed_set(WRITABLE_OBJECT);

    let error = set.count_absent_migration_versions(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &[walked(&written.version_id)]).await.unwrap_err();

    assert!(is_read_quorum(&error), "one drive of four answers, and two are needed: {error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_check_whose_request_ends_while_the_drives_answer_ends_with_the_cancellation() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| drive.raw_read_delay = Some((WRITABLE_OBJECT.into(), Duration::from_millis(300))));
    let written = write_versioned(&pools).await;
    let set = pools.server_pools[0].get_hashed_set(WRITABLE_OBJECT);
    let request = Ctx::background().child();
    let canceler = request.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        canceler.cancel();
    });

    let error = set.count_absent_migration_versions(&request, ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &[walked(&written.version_id)]).await.unwrap_err();

    assert!(s3lite_ctx::is_canceled(&error), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_check_of_a_pool_is_made_under_the_lock_of_the_name_and_a_lock_that_cannot_be_had_ends_it() {
    let (pools, _) = writable_pools(2, 4);
    let written = write_versioned(&pools).await;
    let versions = [walked(&written.version_id), walked(VERSION)];
    let moved = MovedVersions { object: ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), source: 0, versions: &versions };
    assert_eq!(pools.count_absent_migration_versions(&Ctx::background(), moved).await.unwrap(), 1, "the lock is free, the version of the walk that no drive holds is absent");
    assert_eq!(pools.count_absent_migration_versions(&Ctx::background(), MovedVersions { versions: &[], ..moved }).await.unwrap(), 0);

    // another writer holds the name
    let held = pools.new_ns_lock(WRITABLE_BUCKET, &[WRITABLE_OBJECT]);
    let holder = held.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("nobody holds the name yet");
    pools.deps.operation_timeout.timeout.store(Duration::from_millis(100).as_nanos() as i64, Ordering::SeqCst);

    let error = pools.count_absent_migration_versions(&Ctx::background(), moved).await.unwrap_err();
    assert!(!s3lite_ctx::is_canceled(&error), "the lock timed out, the request did not end: {error:#}");

    let request = Ctx::background().child();
    let canceler = request.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        canceler.cancel();
    });
    pools.deps.operation_timeout.timeout.store(Duration::from_secs(30).as_nanos() as i64, Ordering::SeqCst);
    let error = pools.count_absent_migration_versions(&request, moved).await.unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error), "a request that ended while it waited for the lock ends with the cancellation: {error:#}");
    held.unlock_exclusive(holder);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_set_without_drive_slots_is_not_asked_which_versions_are_absent_and_a_missing_drive_counts_as_offline() {
    let object = ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT);
    let versions = [walked(VERSION)];

    let slotless = set_of(4, 2, Vec::new()).count_absent_migration_versions(&Ctx::background(), object, &versions).await.unwrap_err();
    assert!(is_read_quorum(&slotless), "no slot, no proof: {slotless:#}");

    let empty = || -> Option<Arc<dyn StorageAPI>> { Some(drive(|_| {})) };
    let half_missing = set_of(4, 2, vec![None, None, empty(), empty()]);
    assert_eq!(half_missing.count_absent_migration_versions(&Ctx::background(), object, &versions).await.unwrap(), 1, "the two drives that answer hold nothing, the two missing slots are the outage the quorum tolerates");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_set_with_a_drive_whose_metadata_cannot_be_trusted_ends_the_check_with_the_failure_of_that_drive() {
    let object = ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT);
    let corrupt: Option<Arc<dyn StorageAPI>> = Some(drive(raw_read_refused(StorageError::FileCorrupt)));
    let set = set_of(4, 2, vec![corrupt.clone(), corrupt.clone(), corrupt.clone(), corrupt]);

    let error = set.count_absent_migration_versions(&Ctx::background(), object, &[walked(VERSION)]).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FileCorrupt), "{error:#}");
}
