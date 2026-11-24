use super::*;

fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

/// The options a replica of `source` is written with when the target gives the storage class.
async fn options_of(source: &ObjectInfo, storage_class: &str) -> Result<s3c::PutObjectOptions> {
    put_replication_opts(app().host_ports(), &Ctx::background(), storage_class, source).await.map(|(options, _)| options)
}

fn object(entries: &[(&str, &str)]) -> ObjectInfo {
    ObjectInfo { bucket: "bucket".into(), name: "key".into(), version_id: "v1".into(), user_defined: entries.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect(), ..Default::default() }
}

fn recorded(name: &str) -> String {
    format!("{RESERVED_METADATA_PREFIX_LOWER}{name}")
}

#[tokio::test]
async fn the_metadata_of_a_replica_is_the_custom_metadata_of_the_source_and_its_content_headers() {
    let source = ObjectInfo {
        content_type: "text/plain".into(),
        storage_class: "STANDARD".into(),
        user_tags: "team=blue".into(),
        ..object(&[("x-amz-meta-color", "blue"), ("X-Minio-Internal-secret", "1"), ("Content-Type", "text/plain"), ("Content-Language", "en"), ("Cache-Control", "no-cache"), ("Content-Disposition", "inline")])
    };
    let options = options_of(&source, "").await.unwrap();
    assert_eq!(options.user_metadata.get("x-amz-meta-color").map(String::as_str), Some("blue"));
    assert!(!options.user_metadata.contains_key("X-Minio-Internal-secret") && !options.user_metadata.contains_key("Content-Type"));
    assert_eq!((options.content_language.as_str(), options.cache_control.as_str(), options.content_disposition.as_str()), ("en", "no-cache", "inline"));
    assert_eq!(options.storage_class, "STANDARD", "a standard class of the source is kept when the target names none");
    assert_eq!(options.user_tags.get("team").map(String::as_str), Some("blue"));
    assert_eq!(options.internal.source_version_id, "v1");

    assert_eq!(options_of(&source, "REDUCED_REDUNDANCY").await.unwrap().storage_class, "REDUCED_REDUNDANCY", "the target names the class");
    let cold = ObjectInfo { storage_class: "GLACIER".into(), ..source.clone() };
    assert_eq!(options_of(&cold, "").await.unwrap().storage_class, "", "a class that is not standard is left to the target");
    let many_tags = ObjectInfo { user_tags: (0..11).map(|index| format!("k{index}=v")).collect::<Vec<_>>().join("&"), ..source };
    assert!(options_of(&many_tags, "").await.unwrap().user_tags.is_empty(), "tags that are no tags are not sent");
}

#[tokio::test]
async fn the_retention_and_the_legal_hold_of_a_source_are_sent_with_their_ordering_timestamps() {
    let retained = object(&[("x-amz-object-lock-mode", "GOVERNANCE"), ("x-amz-object-lock-retain-until-date", "2099-01-01T00:00:00Z")]);
    let options = options_of(&retained, "").await.unwrap();
    assert_eq!(options.mode.0, "GOVERNANCE");
    assert_eq!(options.internal.retention_timestamp, retained.mod_time, "the version records no ordering timestamp: its modification time orders it");

    let stamped = object(&[("x-amz-object-lock-mode", "GOVERNANCE"), (recorded(OBJECT_LOCK_RETENTION_TIMESTAMP).as_str(), "2024-01-02T03:04:05.000000006Z")]);
    assert_eq!(options_of(&stamped, "").await.unwrap().internal.retention_timestamp.to_rfc3339_nano(), "2024-01-02T03:04:05.000000006Z");
    let removed = object(&[("x-amz-object-lock-retain-until-date", ""), (recorded(OBJECT_LOCK_RETENTION_TIMESTAMP).as_str(), "2024-01-02T03:04:05Z")]);
    assert!(options_of(&removed, "").await.is_ok(), "a removed retention is sent as an update without a value");
    assert!(options_of(&object(&[("x-amz-object-lock-mode", "GOVERNANCE"), ("x-amz-object-lock-retain-until-date", "tomorrow")]), "").await.is_err());
    assert!(options_of(&object(&[(recorded(OBJECT_LOCK_RETENTION_TIMESTAMP).as_str(), "yesterday")]), "").await.is_err());

    let held = options_of(&object(&[("x-amz-object-lock-legal-hold", "ON")]), "").await.unwrap();
    assert_eq!(held.legal_hold.0, "ON");
    let stamped_hold = options_of(&object(&[("x-amz-object-lock-legal-hold", "OFF"), (recorded(OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP).as_str(), "2024-01-02T03:04:05Z")]), "").await.unwrap();
    assert_eq!(stamped_hold.internal.legalhold_timestamp.to_rfc3339_nano(), "2024-01-02T03:04:05Z");
    assert!(options_of(&object(&[("x-amz-object-lock-legal-hold", "ON"), (recorded(OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP).as_str(), "yesterday")]), "").await.is_err());
}

#[tokio::test]
async fn a_replica_of_an_encrypted_object_is_asked_to_be_encrypted_and_a_compressed_ssec_object_is_refused() {
    let sealed_s3 = object(&[(crypto::META_SEALED_KEY_S3, "sealed")]);
    assert!(options_of(&sealed_s3, "").await.unwrap().server_side_encryption.is_some());
    let sealed_kms = object(&[(crypto::META_SEALED_KEY_KMS, "sealed")]);
    assert!(options_of(&sealed_kms, "").await.unwrap().server_side_encryption.is_some());

    let ssec = object(&[(crypto::META_SEALED_KEY_SSEC, "sealed"), ("x-amz-meta-color", "blue")]);
    let options = options_of(&ssec, "").await.unwrap();
    assert!(options.user_metadata.contains_key("x-amz-meta-color"));
    let compressed = object(&[(crypto::META_SEALED_KEY_SSEC, "sealed"), (&format!("{RESERVED_METADATA_PREFIX}compression"), "klauspost/compress/s2")]);
    assert!(options_of(&compressed, "").await.unwrap_err().to_string().contains("compressed SSE-C"));
    let with_checksum = ObjectInfo { checksum: vec![1, 2, 3], ..ssec };
    let options = options_of(&with_checksum, "").await.unwrap();
    assert!(options.user_metadata.contains_key(REPLICATION_SSEC_CHECKSUM_HEADER), "an encrypted checksum goes along as it is");
}
