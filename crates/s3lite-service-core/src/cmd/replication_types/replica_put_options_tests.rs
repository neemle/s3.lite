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

#[tokio::test]
async fn replica_tagging_preserves_recorded_removals_and_legacy_tag_updates() {
    let modified = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    let stamped = Timestamp::from_unix(1_700_000_005, 3).unwrap();
    let tag_stamp_key = recorded(TAGGING_TIMESTAMP);
    let tag_stamp = stamped.to_rfc3339_nano();
    let removed = ObjectInfo {
        mod_time: modified,
        ..object(&[(tag_stamp_key.as_str(), &tag_stamp)])
    };
    let removed = options_of(&removed, "").await.unwrap();
    assert!(removed.user_tags.is_empty());
    assert_eq!(removed.internal.tagging_timestamp, stamped);

    let legacy = ObjectInfo {
        mod_time: modified,
        user_tags: "project=photos".to_owned(),
        ..object(&[])
    };
    let options = options_of(&legacy, "").await.unwrap();
    assert_eq!(options.internal.tagging_timestamp, modified);
    assert_eq!(options.user_tags.get("project").map(String::as_str), Some("photos"));

    let absent = ObjectInfo {
        user_tags: String::new(),
        ..legacy
    };
    assert!(
        options_of(&absent, "")
            .await
            .unwrap()
            .internal
            .tagging_timestamp
            .is_zero()
    );
    let invalid = object(&[(tag_stamp_key.as_str(), "unscheduled")]);
    assert!(options_of(&invalid, "").await.is_err());
}

#[tokio::test]
async fn replica_checksum_options_keep_the_full_object_mode_and_distinguish_composite_transfers() {
    use crate::internal::{hash, http as xhttp};

    let ctx = Ctx::background();
    let config = app().host_ports();
    let mut source = ObjectInfo {
        e_tag: "0123456789abcdef0123456789abcdef".to_owned(),
        ..object(&[])
    };
    let checksum = hash::Checksum {
        type_: hash::CHECKSUM_CRC32 | hash::CHECKSUM_MULTIPART,
        raw: vec![1, 2, 3, 4],
        want_parts: 2,
        ..Default::default()
    };

    let mut full = checksum.clone();
    full.type_ |= hash::CHECKSUM_FULL_OBJECT;
    source.checksum = full.append_to(Vec::new(), None);
    let (options, multipart) = put_replication_opts(config, &ctx, "", &source).await.unwrap();
    assert!(!multipart);
    assert_eq!(options.user_metadata[xhttp::AMZ_CHECKSUM_CRC32], "AQIDBA==");
    assert_eq!(options.user_metadata[xhttp::AMZ_CHECKSUM_ALGO], "CRC32");
    assert_eq!(options.user_metadata[xhttp::AMZ_CHECKSUM_TYPE], "FULL_OBJECT");

    source.checksum = checksum.clone().append_to(Vec::new(), None);
    let (options, multipart) = put_replication_opts(config, &ctx, "", &source).await.unwrap();
    assert!(multipart);
    assert_eq!(options.user_metadata[xhttp::AMZ_CHECKSUM_CRC32], "AQIDBA==-2");
    assert_eq!(options.user_metadata[xhttp::AMZ_CHECKSUM_ALGO], "CRC32");
    assert!(!options.user_metadata.contains_key(xhttp::AMZ_CHECKSUM_TYPE));
}

#[tokio::test]
async fn replica_content_and_revision_fields_survive_a_value_less_retention_update() {
    let modified = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    let expires = Timestamp::from_unix(1_700_000_600, 0).unwrap();
    let removed = Timestamp::from_unix(1_700_000_020, 0).unwrap();
    let source = ObjectInfo {
        mod_time: modified,
        expires,
        e_tag: "source-etag".to_owned(),
        storage_class: "REDUCED_REDUNDANCY".to_owned(),
        content_encoding: "gzip".to_owned(),
        content_type: "application/json".to_owned(),
        ..object(&[
            ("content-language", "fr"),
            ("x-amz-meta-color", "blue"),
            (
                recorded(OBJECT_LOCK_RETENTION_TIMESTAMP).as_str(),
                &removed.to_rfc3339_nano(),
            ),
        ])
    };

    let options = options_of(&source, "").await.unwrap();

    assert_eq!(options.internal.source_version_id, "v1");
    assert_eq!(options.internal.source_m_time, modified);
    assert_eq!(options.internal.source_e_tag, "source-etag");
    assert!(options.internal.replication_request);
    assert_eq!(options.internal.replication_status, s3c::REPLICATION_STATUS_REPLICA);
    assert_eq!(options.internal.retention_timestamp, removed);
    assert!(options.retain_until_date.is_zero());
    assert!(options.mode.0.is_empty());
    assert_eq!(options.expires, expires);
    assert_eq!(options.storage_class, "REDUCED_REDUNDANCY");
    assert_eq!(options.content_type, "application/json");
    assert_eq!(options.content_encoding, "gzip");
    assert_eq!(options.content_language, "fr");
    assert_eq!(
        options.user_metadata,
        std::collections::HashMap::from([("x-amz-meta-color".to_owned(), "blue".to_owned())])
    );
}
