use super::memory_drive_tests::DriveFault;
use super::upload_lifecycle_tests::{
    BUCKET, OBJECT, enable_object_lock, erasure_set, sized_upload_body, upload_body, upload_with_part,
};
use crate::internal::bucket::object::lock::AMZ_OBJECT_LOCK_LEGAL_HOLD;
use crate::internal::{crypto, hash, kms};
use super::super::*;
use std::io::Cursor;
use std::sync::Arc;

#[tokio::test]
async fn completion_of_an_aborted_upload_stays_gone() {
    let (set, _) = erasure_set();
    let started = set.new_multipart_upload(BUCKET, OBJECT, Default::default()).await.unwrap();
    let upload = UploadRef::new(BUCKET, OBJECT, &started.upload_id);
    set.abort_multipart_upload(BUCKET, OBJECT, upload.upload_id, Default::default()).await.unwrap();
    let client =
        CompletePart { part_number: 1, e_tag: "d41d8cd98f00b204e9800998ecf8427e".into(), ..Default::default() };
    let error = set.complete_multipart_upload(upload, &[client], Default::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InvalidUploadID>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn completion_leaves_the_upload_intact_if_a_precondition_cannot_be_checked() {
    let (set, drives) = erasure_set();
    let (id, part) = upload_with_part(&set, b"photo").await;
    for drive in &drives {
        drive.set_fault(Some(DriveFault::ReadMetadata(StorageError::FileAccessDenied)));
    }
    let upload = UploadRef::new(BUCKET, OBJECT, &id);
    let options =
        ObjectOptions { check_precond_fn: Some(Arc::new(|_| Box::pin(async { true }))), ..Default::default() };
    let error = set.complete_multipart_upload(upload, &[part], options).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PrefixAccessDenied>(&error).is_some(), "{error:#}");
    let path = set.get_upload_id_dir(BUCKET, OBJECT, &id);
    assert!(drives.iter().all(|drive| drive.metadata(set.sys().multipart(), &path).is_some()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replica_completion_preserves_errors_from_the_destination_version_lookup() {
    let (set, _) = erasure_set();
    let (id, part) = upload_with_part(&set, b"photo").await;
    let upload = UploadRef::new(BUCKET, OBJECT, &id);
    let options = ObjectOptions {
        replica_lock_reconcile: true,
        replica_object_info: Some(Arc::new(|_, _, _, options| {
            assert_eq!(options.version_id, NULL_VERSION_ID);
            Box::pin(async { Err(StorageError::FileAccessDenied.into()) })
        })),
        ..Default::default()
    };
    let error = set.complete_multipart_upload(upload, &[part], options).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PrefixAccessDenied>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn completion_returns_an_unreadable_part_metadata_error() {
    let (set, drives) = erasure_set();
    let (id, part) = upload_with_part(&set, b"photo").await;
    for drive in &drives {
        drive.set_fault(Some(DriveFault::ReadPartMetadata(StorageError::FileAccessDenied)));
    }
    let upload = UploadRef::new(BUCKET, OBJECT, &id);
    let error = set.complete_multipart_upload(upload, &[part], Default::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileAccessDenied), "{error:#}");
    assert!(drives.iter().all(|drive| drive.metadata(BUCKET, OBJECT).is_none()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn completion_rejects_an_etag_for_a_different_part_body() {
    let (set, _) = erasure_set();
    let (id, actual) = upload_with_part(&set, b"photo").await;
    let upload = UploadRef::new(BUCKET, OBJECT, &id);
    let client = CompletePart { e_tag: "d41d8cd98f00b204e9800998ecf8427e".into(), ..actual.clone() };
    let error = set.complete_multipart_upload(upload, &[client], Default::default()).await.unwrap_err();
    let mismatch = s3lite_errkit::find::<_, InvalidPart>(&error).unwrap();
    assert_eq!(mismatch.exp_e_tag, actual.e_tag);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn completion_cannot_publish_over_a_null_version_under_legal_hold() {
    let (set, drives) = erasure_set();
    let (id, part) = upload_with_part(&set, b"photo").await;
    enable_object_lock(&set);
    let protected =
        ObjectInfo { user_defined: [(AMZ_OBJECT_LOCK_LEGAL_HOLD.into(), "ON".into())].into(), ..Default::default() };
    let options = ObjectOptions {
        replica_object_info: Some(Arc::new(move |_, _, _, probe| {
            assert_eq!(probe.version_id, NULL_VERSION_ID);
            let current = protected.clone();
            Box::pin(async move { Ok(current) })
        })),
        ..Default::default()
    };
    let upload = UploadRef::new(BUCKET, OBJECT, &id);
    let error = set.complete_multipart_upload(upload, &[part], options).await.unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, ObjectLocked>(&error).unwrap().version_id, NULL_VERSION_ID);
    assert!(drives.iter().all(|drive| drive.metadata(BUCKET, OBJECT).is_none()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_checksumming_upload_refuses_another_algorithm_and_a_wrong_final_checksum() {
    let (set, _) = erasure_set();
    let mut options =
        ObjectOptions { want_checksum: hash::new_checksum_string("CRC32", "AAAAAA=="), ..Default::default() };
    let started = set.new_multipart_upload(BUCKET, OBJECT, options.clone()).await.unwrap();
    let upload = UploadRef::new(BUCKET, OBJECT, &started.upload_id);
    let mut body = upload_body(b"");
    body.reader.as_ref().unwrap().add_server_side_checksum_hasher(hash::CHECKSUM_CRC32);
    let stored = set.put_object_part(PartRef { upload, part_id: 1 }, &mut body, options.clone()).await.unwrap();
    let part = CompletePart {
        part_number: 1,
        e_tag: stored.e_tag,
        checksum_crc32: stored.checksum_crc32,
        ..Default::default()
    };
    let wrong_part = CompletePart { checksum_crc32: "/////w==".into(), ..part.clone() };
    let error = set.complete_multipart_upload(upload, &[wrong_part], options.clone()).await.unwrap_err();
    let mismatch = s3lite_errkit::find::<_, InvalidPart>(&error).unwrap();
    assert_eq!(mismatch.part_number, 1);
    assert_eq!(mismatch.exp_e_tag, part.checksum_crc32);
    options.want_checksum = hash::new_checksum_string("CRC32C", "AAAAAA==");
    let error = set.complete_multipart_upload(upload, std::slice::from_ref(&part), options.clone()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InvalidArgument>(&error).is_some(), "{error:#}");
    options.want_checksum = hash::new_checksum_string("CRC32", "/////w==-1");
    let error = set.complete_multipart_upload(upload, &[part], options).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &MultipartChecksumError::CompleteMultipartChecksumMismatch), "{error:#}");
}

async fn sse_s3_part(set: &ErasureObjects) -> (String, CompletePart) {
    let manager = kms::new_builtin("local-key", &[11; 32]).unwrap();
    set.deps.app.cells.cfg.kms.svc_set(Some(Arc::new(*manager)));
    let seal = SealRequest {
        kind: Some(&crypto::S3),
        key_id: "",
        key: &[],
        bucket: BUCKET,
        object: OBJECT,
        crypto_ctx: Default::default(),
    };
    let mut options = ObjectOptions::default();
    let key = new_encrypt_metadata_with(set.deps.host, seal, &mut options.user_defined).await.unwrap();
    let started = set.new_multipart_upload(BUCKET, OBJECT, options.clone()).await.unwrap();
    let upload = UploadRef::new(BUCKET, OBJECT, &started.upload_id);
    let cipher = sio::Config { key: key.0.to_vec(), min_version: sio::VERSION20, ..Default::default() };
    let mut bytes = Vec::new();
    sio::encrypt(&mut bytes, &mut Cursor::new(b"photo"), cipher).unwrap();
    let size = bytes.len() as i64;
    let uploaded = set
        .put_object_part(PartRef { upload, part_id: 1 }, &mut sized_upload_body(bytes, size), options)
        .await
        .unwrap();
    (started.upload_id, CompletePart { part_number: 1, e_tag: uploaded.e_tag, ..Default::default() })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn managed_encryption_completion_propagates_a_lost_key_service() {
    let (set, _) = erasure_set();
    let (id, part) = sse_s3_part(&set).await;
    let upload = UploadRef::new(BUCKET, OBJECT, &id);
    set.deps.app.cells.cfg.kms.svc_set(None);
    let error = set.complete_multipart_upload(upload, &[part], Default::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &EncryptionError::KMSNotConfigured), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn completion_removes_a_part_the_request_leaves_out() {
    let (set, drives) = erasure_set();
    let started = set.new_multipart_upload(BUCKET, OBJECT, Default::default()).await.unwrap();
    let upload = UploadRef::new(BUCKET, OBJECT, &started.upload_id);
    set.put_object_part(PartRef { upload, part_id: 1 }, &mut upload_body(b"first"), Default::default()).await.unwrap();
    let stored = set.put_object_part(PartRef { upload, part_id: 2 }, &mut upload_body(b"second"), Default::default()).await.unwrap();
    let named = CompletePart { part_number: 2, e_tag: stored.e_tag, ..Default::default() };
    let object = set.complete_multipart_upload(upload, &[named], Default::default()).await.unwrap();
    assert_eq!((object.name.as_str(), object.size), (OBJECT, 6));

    let kept: Vec<String> = drives.iter().flat_map(|drive| drive.files_under(BUCKET, &format!("{OBJECT}/"))).collect();
    assert!(kept.iter().any(|path| path.ends_with("/part.2")), "the named part is gone: {kept:?}");
    let leaked: Vec<&String> = kept
        .iter()
        .filter(|path| path.ends_with("/part.1") || path.ends_with("/part.1.meta"))
        .collect();
    assert!(leaked.is_empty(), "the part the request left out stayed with the object: {leaked:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn completion_cleans_the_named_parts_when_the_part_listing_fails() {
    let (set, drives) = erasure_set();
    let (id, part) = upload_with_part(&set, b"photo").await;
    for drive in &drives {
        drive.set_fault(Some(DriveFault::ListDirectory(StorageError::FileAccessDenied)));
    }
    let upload = UploadRef::new(BUCKET, OBJECT, &id);
    let object = set.complete_multipart_upload(upload, &[part], Default::default()).await.unwrap();
    assert_eq!((object.name.as_str(), object.size), (OBJECT, 5));
    assert!(drives.iter().all(|drive| drive.metadata(BUCKET, OBJECT).is_some()));
}
