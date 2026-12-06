use super::*;

#[test]
fn replicated_checksum_metadata_is_consumed_and_replaces_bytes_only_when_decoded() {
    let set = memory_set();
    let mut upload = CompleteUpload {
        set: &set,
        upload: UploadRef::new("photos", "report", "fixed-upload"),
        parts: &[],
        options: ObjectOptions::default(),
    };
    let mut file = FileInfo {
        checksum: Some(vec![1]),
        ..Default::default()
    };
    for (header, expected) in [
        (None, vec![1]),
        (Some("unavailable"), vec![1]),
        (Some("AgME"), vec![2, 3, 4]),
    ] {
        if let Some(encoded) = header {
            upload
                .options
                .user_defined
                .insert(REPLICATION_SSEC_CHECKSUM_HEADER.get().into(), encoded.into());
        }
        upload.accept_replicated_checksum(&mut file);
        assert_eq!(file.checksum.as_deref(), Some(expected.as_slice()));
        assert!(
            !upload
                .options
                .user_defined
                .contains_key(REPLICATION_SSEC_CHECKSUM_HEADER.get())
        );
    }
}

#[tokio::test]
async fn plaintext_preflight_neither_locks_the_namespace_nor_installs_an_encrypter() {
    let set = memory_set();
    let mut upload = CompleteUpload {
        set: &set,
        upload: UploadRef::new("photos", "report", "fixed-upload"),
        parts: &[],
        options: ObjectOptions::default(),
    };
    let metadata = FileInfo::default();
    let checksum = CompletionChecksum::start("photos", &metadata, &upload.options).unwrap();
    assert!(upload.hold_precondition_lock().await.unwrap().is_none());
    assert!(!upload.options.no_lock);
    let encryption = upload.prepare_encryption(&metadata, &checksum).await.unwrap();
    assert!(encryption.object_key.is_empty());
    assert!(!encryption.is_sse_s3);
    assert!(upload.options.encrypt_fn.is_none());
}

#[tokio::test]
async fn customer_encrypted_completion_unseals_only_with_the_request_key() {
    use crate::internal::crypto::{self, Type as _};

    let set = memory_set();
    let mut upload = CompleteUpload {
        set: &set,
        upload: UploadRef::new("photos", "report", "fixed-upload"),
        parts: &[],
        options: ObjectOptions::default(),
    };
    let customer_key = [7; 32];
    let object_key = crypto::ObjectKey([13; 32]);
    let sealed = object_key.seal(&customer_key, [19; 32], &crypto::SSEC.string(), crypto::ObjectPath { bucket: "photos", object: "report" });
    let mut file = upload_metadata("CRC32", "FULL_OBJECT");
    file.metadata = crypto::SSEC.create_metadata(Some(file.metadata), &sealed);
    let checksum = CompletionChecksum::start("photos", &file, &upload.options).unwrap();

    let missing = upload.customer_object_key(&file).await.unwrap_err();
    assert!(s3lite_errkit::has(&missing, &crypto::SseError::MissingCustomerKey));
    upload.options.encrypt_fn = Some(Arc::new(|_, _| vec![7; 31]));
    let short = upload.customer_object_key(&file).await.unwrap_err();
    assert!(s3lite_errkit::has(&short, &crypto::SseError::InvalidCustomerKey));
    upload.options.encrypt_fn = Some(Arc::new(|_, _| vec![8; 32]));
    assert!(upload.customer_object_key(&file).await.is_err());

    upload.options.encrypt_fn = Some(Arc::new(move |label, bytes| {
        assert_eq!(label, "");
        assert!(bytes.is_empty());
        customer_key.to_vec()
    }));
    let encryption = upload.prepare_encryption(&file, &checksum).await.unwrap();
    assert_eq!(encryption.object_key, object_key.0);
    assert!(!encryption.is_sse_s3);
    let seal_checksum = upload.options.encrypt_fn.as_ref().unwrap();
    let plaintext = b"checksum to store";
    assert_ne!(seal_checksum("object-checksum", plaintext), plaintext);
}

#[tokio::test]
async fn managed_encrypted_completion_propagates_an_unavailable_kms() {
    use crate::internal::crypto;
    use crate::EncryptionError;

    let set = memory_set();
    let mut upload = CompleteUpload {
        set: &set,
        upload: UploadRef::new("photos", "report", "fixed-upload"),
        parts: &[],
        options: ObjectOptions::default(),
    };
    for key in [crypto::META_SEALED_KEY_S3, crypto::META_SEALED_KEY_KMS] {
        let file = FileInfo { metadata: HashMap::from([(key.into(), "sealed".into())]), ..Default::default() };
        let checksum = CompletionChecksum::start("photos", &file, &upload.options).unwrap();
        let error = upload.prepare_encryption(&file, &checksum).await.err().unwrap();
        assert!(s3lite_errkit::has(&error, &EncryptionError::KMSNotConfigured));
    }
}

#[tokio::test]
async fn replica_completion_keeps_the_destination_version_tag_revision() {
    use crate::{NULL_VERSION_ID, ObjectInfo, VersionNotFound, tagging_timestamp_key};

    let set = memory_set();
    let mut upload = CompleteUpload {
        set: &set,
        upload: UploadRef::new("photos", "report", "fixed-upload"),
        parts: &[],
        options: ObjectOptions {
            replica_lock_reconcile: true,
            version_suspended: true,
            replica_object_info: Some(Arc::new(|_, bucket, object, options| {
                assert_eq!((bucket.as_str(), object.as_str()), ("photos", "report"));
                assert_eq!(options.version_id, NULL_VERSION_ID);
                assert!(options.no_lock && options.version_suspended);
                Box::pin(async {
                    Ok(ObjectInfo {
                        user_tags: "reviewed=yes".into(),
                        user_defined: HashMap::from([(tagging_timestamp_key(), "2026-11-24T12:00:00Z".into())]),
                        ..Default::default()
                    })
                })
            })),
            ..Default::default()
        },
    };
    let mut file = FileInfo::default();
    upload.reconcile_replica_lock(&mut file).await.unwrap();
    assert_eq!(file.metadata["X-Amz-Tagging"], "reviewed=yes");

    let recorded_version = "0754b65c-2567-4166-8a94-04b635e6d920";
    file.version_id = recorded_version.into();
    upload.options.replica_object_info = Some(Arc::new(move |_, bucket, object, options| {
        assert_eq!(options.version_id, recorded_version);
        Box::pin(async move { Err(VersionNotFound { bucket, object, version_id: options.version_id, ..Default::default() }.into()) })
    }));
    upload.reconcile_replica_lock(&mut file).await.unwrap();
    assert_eq!(file.metadata["X-Amz-Tagging"], "reviewed=yes");

    upload.options.replica_object_info = Some(Arc::new(|_, _, _, _| Box::pin(async { Err(crate::StorageError::DiskAccessDenied.into()) })));
    let denied = upload.reconcile_replica_lock(&mut file).await.unwrap_err();
    assert!(denied.to_string().contains("access denied"), "{denied:#}");
}
