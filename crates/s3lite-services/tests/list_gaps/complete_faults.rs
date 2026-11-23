//! The completion of an upload under the conditions of a replica, of a data movement and of a speed test, and with drives
//! that fail at the rename: what the caller is told and what is left on the drives.
use crate::drive_set::DriveSet;
use anyhow::anyhow;
use crate::parts::{BUCKET, complete, named, open_upload, pattern, put_part, upload_candidates};
use crate::prelude::Result;
use s3lite_config::internal::config::drive;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::engine_vocab::ReplicaContentGuardFn;
use s3lite_ports::cmd::object_api_interface::{GetObjectInfoFn, ObjectOptions};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::done;
use s3lite_types::cmd::{CompletePart, ObjectInfo};
use s3lite_types::cmd::storage_errors::StorageError;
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
use futures::FutureExt as _;
use std::collections::HashMap;
use std::sync::Arc;

const REPLICATION_CHECKSUM_HEADER: &str = "X-Minio-Replication-Ssec-Crc";

/// A resolver of the object across the pools that always gives this answer.
fn resolver_of(answer: impl Fn() -> Result<ObjectInfo> + Send + Sync + 'static) -> GetObjectInfoFn {
    let answer = Arc::new(answer);
    Arc::new(move |_ctx: Ctx, _bucket: String, _object: String, _options: ObjectOptions| {
        let answer = answer.clone();
        async move { answer() }.boxed()
    })
}

async fn one_part_upload(set: &DriveSet, object: &str, options: ObjectOptions, data: &[u8]) -> (String, CompletePart) {
    let upload_id = open_upload(set, object, options).await;
    let part = put_part(set, (object, &upload_id), 1, data, None).await;
    (upload_id, named(&part))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_completion_that_names_one_of_two_parts_leaves_the_other_part_out_of_the_object() {
    let set = DriveSet::start("lg-complete-subset").await;
    let upload_id = open_upload(&set, "obj", ObjectOptions::default()).await;
    let first = put_part(&set, ("obj", &upload_id), 1, &pattern(100, 1), None).await;
    let second = put_part(&set, ("obj", &upload_id), 2, &pattern(200, 2), None).await;
    assert_ne!(first.e_tag, second.e_tag);
    let done = complete(&set, "obj", &upload_id, &[named(&second)], ObjectOptions::default()).await.expect("complete");
    assert_eq!(done.size, 200, "only the part that was named is in the object");
    assert_eq!(set.read(BUCKET, "obj").await.unwrap(), pattern(200, 2));
    assert!(upload_candidates(&set, 0).is_empty(), "the files of the part that was left out went with the upload");
}

// BUG (reported, not fixed): `part_paths_to_clean` walks the parts of `current`, which only holds the parts the request names,
// so the `part.N` file of a part the request leaves out is never among the paths removed before the final rename: it moves
// into the data directory of the object together with its `part.N.meta`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "bug: the files of a part that the completion leaves out stay in the data directory of the object"]
async fn the_files_of_a_part_the_completion_leaves_out_are_not_kept_with_the_object() {
    let set = DriveSet::start("lg-complete-subset-leak").await;
    let upload_id = open_upload(&set, "obj", ObjectOptions::default()).await;
    put_part(&set, ("obj", &upload_id), 1, &pattern(100, 1), None).await;
    let second = put_part(&set, ("obj", &upload_id), 2, &pattern(200, 2), None).await;
    complete(&set, "obj", &upload_id, &[named(&second)], ObjectOptions::default()).await.expect("complete");
    let mut stored: Vec<String> = Vec::new();
    for drive in 0..4 {
        stored.extend(files_below(&set.directory(drive).join(BUCKET).join("obj")).into_iter().filter(|name| name.starts_with("part.")));
    }
    stored.sort();
    stored.dedup();
    assert_eq!(stored, ["part.2"], "the file of the part that was left out is not kept with the object");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_etag_and_the_checksum_a_replica_carries_are_kept_by_the_completion() {
    let set = DriveSet::start("lg-complete-replica-headers").await;
    use base64::Engine as _;
    let sealed_checksum = b"sealed checksum of the source".to_vec();
    let mut user_defined = HashMap::new();
    user_defined.insert("etag".to_string(), "0123456789abcdef0123456789abcdef-1".to_string());
    user_defined.insert(REPLICATION_CHECKSUM_HEADER.to_string(), base64::engine::general_purpose::STANDARD.encode(&sealed_checksum));
    let (upload_id, part) = one_part_upload(&set, "obj", ObjectOptions::default(), &pattern(100, 1)).await;
    let options = ObjectOptions { user_defined, no_audit_log: true, speedtest: true, ..Default::default() };
    let done = complete(&set, "obj", &upload_id, &[part], options).await.expect("complete");
    assert_eq!(done.e_tag, "0123456789abcdef0123456789abcdef-1", "the ETag of the request, not the one of the parts");
    assert_eq!(done.checksum, sealed_checksum, "the checksum of a replica is stored as it came");

    let mut garbled = HashMap::new();
    garbled.insert(REPLICATION_CHECKSUM_HEADER.to_string(), "not base64 at all!".to_string());
    let (upload_id, part) = one_part_upload(&set, "other", ObjectOptions::default(), &pattern(100, 2)).await;
    let done = complete(&set, "other", &upload_id, &[part], ObjectOptions { user_defined: garbled, ..Default::default() }).await.expect("complete");
    assert!(done.checksum.is_empty(), "a checksum that cannot be read is dropped");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_data_movement_or_a_lock_reconcile_may_replace_an_existing_object_and_a_plain_completion_checks_the_lock() {
    let set = DriveSet::start("lg-complete-movement").await;
    set.put(BUCKET, "obj", b"the object that is there").await.unwrap();
    for options in [ObjectOptions { data_movement: true, ..Default::default() }, ObjectOptions { replica_lock_reconcile: true, ..Default::default() }, ObjectOptions::default()] {
        let (upload_id, part) = one_part_upload(&set, "obj", ObjectOptions::default(), &pattern(100, 3)).await;
        complete(&set, "obj", &upload_id, &[part], options).await.expect("the object may be replaced");
    }
    assert_eq!(set.read(BUCKET, "obj").await.unwrap(), pattern(100, 3));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replica_is_ordered_against_the_object_the_pools_resolve_and_an_error_of_the_resolver_is_the_answer() {
    let set = DriveSet::start("lg-complete-reconcile").await;
    let lock_options = |resolver: GetObjectInfoFn| ObjectOptions { replica_lock_reconcile: true, replication_request: true, replica_object_info: Some(resolver), ..Default::default() };

    let (upload_id, part) = one_part_upload(&set, "obj", ObjectOptions::default(), &pattern(100, 4)).await;
    let mut held = ObjectInfo::default();
    held.user_defined.insert("x-amz-object-lock-mode".to_string(), "GOVERNANCE".to_string());
    held.user_defined.insert("x-amz-object-lock-retain-until-date".to_string(), "2099-01-01T00:00:00Z".to_string());
    held.user_tags = "colour=blue".to_string();
    let resolver = resolver_of(move || Ok(held.clone()));
    let done = complete(&set, "obj", &upload_id, &[part], lock_options(resolver)).await.expect("the object of another pool is ordered against");
    assert_eq!(done.size, 100);

    let (upload_id, part) = one_part_upload(&set, "failing", ObjectOptions::default(), &pattern(100, 5)).await;
    let broken = resolver_of(|| Err(anyhow::anyhow!("the resolver is out of order")));
    let refused = complete(&set, "failing", &upload_id, std::slice::from_ref(&part), lock_options(broken)).await.unwrap_err();
    assert!(refused.to_string().contains("out of order"), "{refused}");
    let absent = resolver_of(|| Err(anyhow::Error::new(ObjectNotFound::default())));
    complete(&set, "failing", &upload_id, &[part], lock_options(absent)).await.expect("no version to order against: the upload keeps its own lock");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_completion_under_a_version_that_exists_is_refused_and_one_under_a_free_version_goes_through() {
    let set = DriveSet::start("lg-complete-version").await;
    let versioned = |resolver: Option<GetObjectInfoFn>| ObjectOptions { versioned: true, replica_object_info: resolver, ..Default::default() };
    let (upload_id, part) = one_part_upload(&set, "obj", versioned(None), &pattern(100, 6)).await;
    let parts = [part];

    let found = resolver_of(|| Ok(ObjectInfo::default()));
    let taken = complete(&set, "obj", &upload_id, &parts, versioned(Some(found))).await.unwrap_err();
    assert!(!taken.to_string().is_empty(), "the version of the upload is held by an object already: {taken}");
    let marker = resolver_of(|| Err(anyhow::Error::new(MethodNotAllowed::default())));
    let marker_refused = complete(&set, "obj", &upload_id, &parts, versioned(Some(marker))).await.unwrap_err();
    assert_eq!(marker_refused.to_string(), taken.to_string(), "a delete marker of that version holds it as well");
    let broken = resolver_of(|| Err(anyhow::anyhow!("the resolver is out of order")));
    let refused = complete(&set, "obj", &upload_id, &parts, versioned(Some(broken))).await.unwrap_err();
    assert!(refused.to_string().contains("out of order"), "{refused}");
    let free = resolver_of(|| Err(anyhow::Error::new(VersionNotFound::default())));
    let done = complete(&set, "obj", &upload_id, &parts, versioned(Some(free))).await.expect("the version is free");
    assert!(!done.version_id.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replica_whose_content_the_guard_refuses_is_not_committed() {
    let set = DriveSet::start("lg-complete-guard").await;
    let (upload_id, part) = one_part_upload(&set, "obj", ObjectOptions::default(), &pattern(100, 7)).await;
    let guard: ReplicaContentGuardFn = Arc::new(|_ctx, _bucket, _object, _incoming, _open| async { Err(anyhow::anyhow!("the content differs from the replica of another pool")) }.boxed());
    let options = ObjectOptions { replication_request: true, replica_content_guard: Some(guard), ..Default::default() };
    let refused = complete(&set, "obj", &upload_id, std::slice::from_ref(&part), options).await.unwrap_err();
    assert!(refused.to_string().contains("differs"), "{refused}");
    assert!(set.read(BUCKET, "obj").await.is_err(), "nothing was committed");
    complete(&set, "obj", &upload_id, &[part], ObjectOptions::default()).await.expect("the upload is still open");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_completion_goes_through_with_a_drive_that_fails_the_rename_or_is_gone_and_fails_without_quorum() {
    let set = DriveSet::start("lg-complete-rename").await;
    let (upload_id, part) = one_part_upload(&set, "degraded", ObjectOptions::default(), &pattern(3000, 8)).await;
    set.drives[0].fail("rename_data", || StorageError::FaultyDisk);
    complete(&set, "degraded", &upload_id, &[part], ObjectOptions::default()).await.expect("one drive may miss the rename");
    assert_eq!(set.read(BUCKET, "degraded").await.unwrap(), pattern(3000, 8));

    set.drives[0].clear();
    let (upload_id, part) = one_part_upload(&set, "gone", ObjectOptions::default(), &pattern(3000, 9)).await;
    set.drives[1].go_offline();
    complete(&set, "gone", &upload_id, &[part], ObjectOptions::default()).await.expect("one drive may be gone");
    assert_eq!(set.read(BUCKET, "gone").await.unwrap(), pattern(3000, 9));

    set.drives[1].clear();
    let (upload_id, part) = one_part_upload(&set, "refused", ObjectOptions::default(), &pattern(3000, 10)).await;
    for drive in &set.drives[..2] {
        drive.fail("rename_data", || StorageError::FaultyDisk);
    }
    let refused = complete(&set, "refused", &upload_id, &[part], ObjectOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&refused).is_some(), "{refused}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_old_data_of_a_replaced_object_that_cannot_be_deleted_fails_the_completion() {
    let set = DriveSet::start("lg-complete-old-data").await;
    set.put(BUCKET, "obj", &pattern(500, 1)).await.unwrap();
    let (upload_id, part) = one_part_upload(&set, "obj", ObjectOptions::default(), &pattern(600, 2)).await;
    for drive in &set.drives[..3] {
        drive.fail("delete", || StorageError::FaultyDisk);
    }
    let refused = complete(&set, "obj", &upload_id, &[part], ObjectOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&refused).is_some(), "{refused}");
}

/// The names of the files below a directory.
fn files_below(directory: &std::path::Path) -> Vec<String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(directory).into_iter().flatten().flatten() {
        if entry.path().is_dir() {
            found.extend(files_below(&entry.path()));
        } else {
            found.push(entry.file_name().to_string_lossy().to_string());
        }
    }
    found
}
