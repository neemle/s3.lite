use super::{CompleteUpload, PartTotals, StoredUpload};
use crate::internal::bucket::object::lock::AMZ_OBJECT_LOCK_LEGAL_HOLD;
use crate::prelude::Result;
use super::super::super::*;
use std::sync::{Arc, Mutex};

const VERSION: &str = "8c8f1b7f-b38f-4e62-9807-cff38e382292";

fn completion(set: &ErasureObjects, options: ObjectOptions) -> CompleteUpload<'_> {
    CompleteUpload { set, upload: UploadRef::new("photos", "report", "fixed-upload"), parts: &[], options }
}

fn version_reader(reply: fn() -> Result<ObjectInfo>) -> GetObjectInfoFn {
    Arc::new(move |_, bucket, object, options| {
        assert_eq!((bucket.as_str(), object.as_str()), ("photos", "report"));
        assert_eq!(options.version_id, VERSION);
        assert!(options.no_lock);
        Box::pin(async move { reply() })
    })
}

#[tokio::test]
async fn overwrite_preserves_a_protected_version_during_data_movement() {
    let (set, _) = crate::erasure_multipart::upload_lifecycle_tests::erasure_set();
    let options = ObjectOptions {
        refuse_locked_overwrite: true,
        data_movement: true,
        replica_object_info: Some(version_reader(|| {
            Ok(ObjectInfo {
                user_defined: [(AMZ_OBJECT_LOCK_LEGAL_HOLD.into(), "ON".into())].into(),
                ..Default::default()
            })
        })),
        ..Default::default()
    };
    let upload = completion(&set, options);
    let file = FileInfo { version_id: VERSION.into(), ..Default::default() };
    let error = upload.check_overwrite_allowed(&file).await.unwrap_err();
    let locked = s3lite_errkit::find::<_, ObjectLocked>(&error).unwrap();
    assert_eq!(locked.version_id, VERSION);
}

#[tokio::test]
async fn completing_a_named_version_requires_that_version_to_be_absent() {
    let (set, _) = crate::erasure_multipart::upload_lifecycle_tests::erasure_set();
    let mut upload = completion(&set, ObjectOptions { versioned: true, ..Default::default() });
    let file = FileInfo { version_id: VERSION.into(), ..Default::default() };
    let existing: [fn() -> Result<ObjectInfo>; 2] =
        [|| Ok(ObjectInfo::default()), || Err(MethodNotAllowed::default().into())];
    for reply in existing {
        upload.options.replica_object_info = Some(version_reader(reply));
        let error = upload.check_overwrite_allowed(&file).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &AuthTokenError::Authentication), "{error:#}");
    }
    upload.options.replica_object_info = Some(version_reader(|| Err(ObjectNotFound::default().into())));
    upload.check_overwrite_allowed(&file).await.unwrap();
    upload.options.replica_object_info = Some(version_reader(|| Err(VersionNotFound::default().into())));
    upload.check_overwrite_allowed(&file).await.unwrap();
    upload.options.replica_object_info = Some(version_reader(|| Err(StorageError::FileCorrupt.into())));
    assert!(upload.check_overwrite_allowed(&file).await.is_err());
}

#[tokio::test]
async fn an_explicit_null_version_uses_the_bucket_overwrite_policy() {
    let (set, _) = crate::erasure_multipart::upload_lifecycle_tests::erasure_set();
    crate::erasure_multipart::upload_lifecycle_tests::enable_object_lock(&set);
    let upload = completion(
        &set,
        ObjectOptions {
            version_suspended: true,
            replica_object_info: Some(Arc::new(|_, _, _, options| {
                assert_eq!(options.version_id, NULL_VERSION_ID);
                let protected = ObjectInfo {
                    user_defined: [(AMZ_OBJECT_LOCK_LEGAL_HOLD.into(), "ON".into())].into(),
                    ..Default::default()
                };
                Box::pin(async { Ok(protected) })
            })),
            ..Default::default()
        },
    );
    let file = FileInfo { version_id: NULL_VERSION_ID.into(), ..Default::default() };
    let error = upload.check_overwrite_allowed(&file).await.unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, ObjectLocked>(&error).unwrap().version_id, NULL_VERSION_ID);
}

#[tokio::test]
async fn replica_and_data_movement_completions_can_replace_their_existing_version() {
    let (set, _) = crate::erasure_multipart::upload_lifecycle_tests::erasure_set();
    let file = FileInfo { version_id: VERSION.into(), ..Default::default() };
    for replication_request in [true, false] {
        let options = ObjectOptions {
            replication_request,
            data_movement: !replication_request,
            versioned: true,
            replica_object_info: Some(version_reader(|| Ok(ObjectInfo::default()))),
            ..Default::default()
        };
        completion(&set, options).check_overwrite_allowed(&file).await.unwrap();
    }
}

#[tokio::test]
async fn sse_c_completion_needs_the_customer_key_when_a_checksum_must_be_sealed() {
    use super::completion_checksum::CompletionChecksum;
    use crate::internal::crypto::{self, Type as _};
    use crate::internal::hash;

    let (set, _) = crate::erasure_multipart::upload_lifecycle_tests::erasure_set();
    let mut upload = completion(&set, ObjectOptions::default());
    let path = crypto::ObjectPath { bucket: "photos", object: "report" };
    let sealed = crypto::ObjectKey([3; 32]).seal(&[5; 32], [2; 32], &crypto::SSEC.string(), path);
    let mut file = FileInfo { metadata: crypto::SSEC.create_metadata(None, &sealed), ..Default::default() };
    let checksum = CompletionChecksum::start("photos", &file, &upload.options).unwrap();
    let encryption = upload.prepare_encryption(&file, &checksum).await.unwrap();
    assert!(encryption.object_key.is_empty());
    assert!(!encryption.is_sse_s3);
    assert!(upload.options.encrypt_fn.is_none());

    file.metadata.insert(hash::SRV_MULTIPART_CHECKSUM.get().into(), "CRC32".into());
    let checksum = CompletionChecksum::start("photos", &file, &upload.options).unwrap();
    let error = upload.prepare_encryption(&file, &checksum).await.err().unwrap();
    assert!(s3lite_errkit::has(&error, &crypto::SseError::MissingCustomerKey), "{error:#}");
}

#[tokio::test]
async fn sse_s3_completion_encrypts_checksums_with_the_unsealed_object_key() {
    use super::completion_checksum::CompletionChecksum;
    use crate::internal::{crypto, kms};

    let (set, _) = crate::erasure_multipart::upload_lifecycle_tests::erasure_set();
    let manager = kms::new_builtin("local-key", &[9; 32]).unwrap();
    set.deps.app.cells.cfg.kms.svc_set(Some(Arc::new(*manager)));
    let mut upload = completion(&set, ObjectOptions::default());
    let mut file = FileInfo::default();
    let request = SealRequest {
        kind: Some(&crypto::S3),
        key_id: "",
        key: &[],
        bucket: "photos",
        object: "report",
        crypto_ctx: Default::default(),
    };
    let key = new_encrypt_metadata_with(set.deps.host, request, &mut file.metadata).await.unwrap();
    let checksum = CompletionChecksum::start("photos", &file, &upload.options).unwrap();
    let encryption = upload.prepare_encryption(&file, &checksum).await.unwrap();
    assert!(encryption.is_sse_s3);
    assert_eq!(encryption.object_key, key.0);
    let seal = upload.options.encrypt_fn.unwrap();
    assert_ne!(seal("checksum", b"digest"), b"digest");
}

#[test]
fn replica_completion_keeps_its_etag_and_reported_actual_size() {
    let (set, _) = crate::erasure_multipart::upload_lifecycle_tests::erasure_set();
    let mut upload = completion(&set, ObjectOptions { replication_request: true, ..Default::default() });
    let etag = "f272ebc041c0f0d5af76217e8a39432e";
    let actual_size = format!("{RESERVED_METADATA_PREFIX}actual-size");
    let totals = PartTotals { size: 110, actual_size: 14 };
    let mut file = FileInfo { metadata: [("etag".into(), etag.into())].into(), ..Default::default() };
    upload.seal_metadata(&mut file, &totals);
    assert_eq!(file.metadata["etag"], etag);
    assert!(!file.metadata.contains_key(&actual_size));

    file.metadata.remove("etag");
    upload.options.user_defined.insert("etag".into(), etag.into());
    upload.options.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}Actual-Object-Size"), "91".into());
    upload.seal_metadata(&mut file, &totals);
    assert_eq!(file.metadata["etag"], etag);
    assert_eq!(file.metadata[&actual_size], "91");
}

#[test]
fn completion_marks_objects_written_during_data_movement() {
    let (set, _) = crate::erasure_multipart::upload_lifecycle_tests::erasure_set();
    let upload = completion(&set, ObjectOptions { data_movement: true, ..Default::default() });
    let mut file = FileInfo::default();
    upload.seal_metadata(&mut file, &PartTotals { size: 19, actual_size: 19 });
    assert_eq!(file.metadata[&*X_SRV_DATA_MOV], "true");
}

#[test]
fn recorded_empty_part_checksums_remain_absent_in_the_committed_metadata() {
    let (set, _) = crate::erasure_multipart::upload_lifecycle_tests::erasure_set();
    let parts = [CompletePart { part_number: 1, ..Default::default() }];
    let mut upload = completion(&set, ObjectOptions::default());
    upload.parts = &parts;
    let reported = ObjectPartInfo { number: 1, checksums: Some(Default::default()), ..Default::default() };
    let mut metadata = FileInfo::default();
    upload.record_stored_parts(&mut metadata, &[reported]).unwrap();
    assert_eq!(metadata.parts[0].number, 1);
    assert!(metadata.parts[0].checksums.is_none());
}

#[test]
fn incomplete_renames_queue_healing_and_speedtests_leave_no_repair() {
    let (set, _) = crate::erasure_multipart::upload_lifecycle_tests::erasure_set();
    let events = Arc::new(Mutex::new(Vec::<PartialOperation>::new()));
    let recorded = events.clone();
    set.deps.heal.mrf_partial_op_hook.store(Some(Arc::new(Box::new(move |op| recorded.lock().unwrap().push(op)))));
    let mut upload = completion(&set, ObjectOptions::default());
    let stored = StoredUpload {
        online_disks: vec![None],
        file_info: FileInfo { version_id: VERSION.into(), ..Default::default() },
        parts_metadata: Vec::new(),
        upload_id_path: "fixed-upload".into(),
        read_quorum: 2,
        write_quorum: 3,
    };
    let versions = uuid::Uuid::parse_str(VERSION).unwrap().into_bytes();
    upload.queue_partial_heal(&stored, &versions);
    upload.queue_partial_heal(&stored, &[]);
    upload.options.speedtest = true;
    upload.queue_partial_heal(&stored, &versions);
    let events = events.lock().unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!((events[0].bucket.as_str(), events[0].object.as_str()), ("photos", "report"));
    assert_eq!(events[0].versions, versions);
    assert_eq!(events[1].version_id, VERSION);
}
