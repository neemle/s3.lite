//! The options of a multipart upload and of its completion: preconditions, versions, the ETag a caller keeps, the metadata a
//! replica or a data movement carries and the locks a completion holds.
use crate::drive_set::DriveSet;
use s3lite_config::internal::config::drive;
use s3lite_pools::{ErasureObjectsErasureMultipart1, ErasureObjectsErasureMultipart4, ErasureObjectsErasureMultipart5};
use s3lite_ports::cmd::object_api_interface::{CheckPreconditionFn, ObjectOptions};
use s3lite_ports::ports::object::{ObjectLayer, PartRef, UploadRef};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{BucketMetadataStore, done};
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration};
use s3lite_types::cmd::{CompletePart, InvalidPart, ObjectInfo, PreConditionFailed, is_err_object_not_found};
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
use crate::support::reader_of;
use std::collections::HashMap;
use std::sync::Arc;

const BUCKET: &str = "bkt";

fn precondition(holds: bool) -> CheckPreconditionFn {
    Arc::new(move |_info: ObjectInfo| Box::pin(async move { holds }))
}

async fn one_part_upload(set: &DriveSet, object: &str, options: ObjectOptions) -> (String, CompletePart) {
    let upload_id = set.set.new_multipart_upload(BUCKET, object, options).await.expect("new upload").upload_id;
    let part = PartRef { upload: UploadRef::new(BUCKET, object, &upload_id), part_id: 1 };
    let stored = set.set.put_object_part(part, &mut reader_of(&[5u8; 4096]), ObjectOptions::default()).await.expect("part");
    (upload_id, CompletePart { part_number: 1, e_tag: stored.e_tag, ..Default::default() })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_precondition_that_holds_for_the_stored_object_refuses_a_new_upload_and_its_completion() {
    let set = DriveSet::start("mpo-precondition").await;
    set.put(BUCKET, "obj", b"existing").await.unwrap();

    let refused = set.set.new_multipart_upload(BUCKET, "obj", ObjectOptions { check_precond_fn: Some(precondition(true)), ..Default::default() }).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&refused).is_some(), "{refused}");
    set.set.new_multipart_upload(BUCKET, "obj", ObjectOptions { check_precond_fn: Some(precondition(false)), ..Default::default() }).await.expect("the precondition does not hold");
    set.set.new_multipart_upload(BUCKET, "obj", ObjectOptions { check_precond_fn: Some(precondition(true)), no_lock: true, ..Default::default() }).await.unwrap_err();

    let (upload_id, part) = one_part_upload(&set, "obj", ObjectOptions::default()).await;
    let upload = UploadRef::new(BUCKET, "obj", &upload_id);
    let refused = set.set.complete_multipart_upload(upload, std::slice::from_ref(&part), ObjectOptions { check_precond_fn: Some(precondition(true)), ..Default::default() }).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&refused).is_some(), "{refused}");
    set.set.complete_multipart_upload(upload, std::slice::from_ref(&part), ObjectOptions { check_precond_fn: Some(precondition(false)), ..Default::default() }).await.expect("complete");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_precondition_on_an_object_that_is_not_there_holds_back_only_a_request_that_wants_a_match() {
    let set = DriveSet::start("mpo-precondition-missing").await;
    set.set.new_multipart_upload(BUCKET, "absent", ObjectOptions { check_precond_fn: Some(precondition(true)), ..Default::default() }).await.expect("an If-None-Match upload may go on");
    let error = set.set.new_multipart_upload(BUCKET, "absent", ObjectOptions { check_precond_fn: Some(precondition(true)), has_if_match: true, ..Default::default() }).await.unwrap_err();
    assert!(is_err_object_not_found(&error), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_upload_takes_its_content_type_from_the_extension_and_a_version_when_the_bucket_is_versioned() {
    let set = DriveSet::start("mpo-metadata").await;
    let (upload_id, part) = one_part_upload(&set, "notes.txt", ObjectOptions { versioned: true, ..Default::default() }).await;
    let info = set.set.get_multipart_info(BUCKET, "notes.txt", &upload_id, ObjectOptions::default()).await.unwrap();
    assert_eq!(info.user_defined.get("content-type").map(String::as_str), Some("text/plain"));
    let done = set.set.complete_multipart_upload(UploadRef::new(BUCKET, "notes.txt", &upload_id), &[part], ObjectOptions { versioned: true, ..Default::default() }).await.expect("complete");
    assert!(!done.version_id.is_empty(), "a versioned bucket gives the object a version");
    assert_eq!(done.content_type, "text/plain");

    let mut user_defined = HashMap::new();
    user_defined.insert("x-amz-storage-class".to_string(), "STANDARD".to_string());
    user_defined.insert("content-type".to_string(), "application/x-custom".to_string());
    let (upload_id, _) = one_part_upload(&set, "plain.bin", ObjectOptions { user_defined, ..Default::default() }).await;
    let info = set.set.get_multipart_info(BUCKET, "plain.bin", &upload_id, ObjectOptions::default()).await.unwrap();
    assert!(!info.user_defined.contains_key("x-amz-storage-class"), "the standard storage class is not stored");
    assert_eq!(info.user_defined.get("content-type").map(String::as_str), Some("application/x-custom"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_etag_a_caller_keeps_is_the_etag_of_the_object() {
    let set = DriveSet::start("mpo-etag").await;
    let (upload_id, part) = one_part_upload(&set, "obj", ObjectOptions { preserve_e_tag: "0123456789abcdef0123456789abcdef-1".to_string(), ..Default::default() }).await;
    let done = set.set.complete_multipart_upload(UploadRef::new(BUCKET, "obj", &upload_id), &[part], ObjectOptions::default()).await.expect("complete");
    assert_eq!(done.e_tag, "0123456789abcdef0123456789abcdef-1");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replicated_completion_keeps_the_size_data_movement_and_modification_time_of_the_source() {
    let set = DriveSet::start("mpo-replica").await;
    let (upload_id, part) = one_part_upload(&set, "obj", ObjectOptions::default()).await;
    let mut user_defined = HashMap::new();
    user_defined.insert(format!("{}Actual-Object-Size", s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX), "4096".to_string());
    let modified = s3lite_time::Timestamp(chrono::Utc::now() - chrono::Duration::days(2));
    let options = ObjectOptions { replication_request: true, user_defined, m_time: modified, data_movement: true, ..Default::default() };
    let done = set.set.complete_multipart_upload(UploadRef::new(BUCKET, "obj", &upload_id), &[part], options).await.expect("complete");
    assert_eq!(done.mod_time, modified);
    assert_eq!(done.size, 4096);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_completion_that_reconciles_a_replica_lock_holds_the_object_lock_and_a_missing_object_is_fine() {
    let set = DriveSet::start("mpo-reconcile").await;
    let (upload_id, part) = one_part_upload(&set, "obj", ObjectOptions::default()).await;
    let options = ObjectOptions { replica_lock_reconcile: true, replication_request: true, ..Default::default() };
    set.set.complete_multipart_upload(UploadRef::new(BUCKET, "obj", &upload_id), &[part], options).await.expect("complete");
    let (upload_id, part) = one_part_upload(&set, "obj", ObjectOptions::default()).await;
    let held = ObjectOptions { replica_lock_reconcile: true, replication_request: true, no_lock: true, ..Default::default() };
    set.set.complete_multipart_upload(UploadRef::new(BUCKET, "obj", &upload_id), &[part], held).await.expect("the caller holds the lock");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_part_whose_stored_number_does_not_match_the_requested_one_is_an_invalid_part() {
    let set = DriveSet::start("mpo-part-number").await;
    let upload_id = set.set.new_multipart_upload(BUCKET, "obj", ObjectOptions::default()).await.unwrap().upload_id;
    let first = set.set.put_object_part(PartRef { upload: UploadRef::new(BUCKET, "obj", &upload_id), part_id: 1 }, &mut reader_of(&[1u8; 100]), ObjectOptions::default()).await.unwrap();
    // the metadata of part 1 sits in the file of part 2: the part numbers of the request and of the file disagree
    for drive in 0..4 {
        let multipart = set.system_directory(drive).join("multipart");
        let sha_dir = std::fs::read_dir(&multipart).unwrap().flatten().next().unwrap().path();
        let upload_dir = std::fs::read_dir(&sha_dir).unwrap().flatten().next().unwrap().path();
        let data_dir = std::fs::read_dir(&upload_dir).unwrap().flatten().find(|entry| entry.path().is_dir()).unwrap().path();
        std::fs::copy(data_dir.join("part.1.meta"), data_dir.join("part.2.meta")).unwrap();
        std::fs::copy(data_dir.join("part.1"), data_dir.join("part.2")).unwrap();
    }
    let error = set.set.complete_multipart_upload(UploadRef::new(BUCKET, "obj", &upload_id), &[CompletePart { part_number: 2, e_tag: first.e_tag, ..Default::default() }], ObjectOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InvalidPart>(&error).is_some(), "{error}");
}
