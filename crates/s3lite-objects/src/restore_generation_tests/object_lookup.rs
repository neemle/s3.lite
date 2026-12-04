use super::*;
use crate::internal::bucket::replication;
use s3lite_ports::ports::object::{CopySpec, ObjectRef};
use s3lite_time::Timestamp;
use tokio::io::AsyncReadExt;

#[tokio::test]
async fn metadata_reads_report_the_object_version_and_size() {
    let info = object_info();
    let set = erasure_set_with_version(&info);
    let address = address(&info);
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };

    let latest = set
        .get_object_info(address.bucket, address.object, options.clone())
        .await
        .unwrap();
    assert_eq!(latest.version_id, info.version_id);
    assert_eq!(latest.size, info.size);
    assert_eq!(latest.mod_time, info.mod_time);

    let options = ObjectOptions {
        version_id: info.version_id.clone(),
        ..options
    };
    let (specific, quorum, error) = set
        .get_object_info_and_quorum(address.bucket, address.object, &options)
        .await;
    assert!(error.is_none());
    assert_eq!(specific.version_id, latest.version_id);
    assert_eq!(specific.name, address.object);
    assert_eq!(
        quorum, 3,
        "two data shards and two parity shards require a strict write majority"
    );
}

#[tokio::test]
async fn metadata_reads_retain_delete_marker_information_for_the_error_response() {
    let mut info = object_info();
    info.deleted = true;
    let set = erasure_set_with_version(&info);
    let address = address(&info);
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let (latest, error) = set
        .get_object_info_full(address.bucket, address.object, options.clone())
        .await;
    assert!(latest.delete_marker);
    assert_eq!(latest.version_id, info.version_id);
    assert!(is_err_object_not_found(&error.unwrap()));

    let options = ObjectOptions {
        version_id: info.version_id.clone(),
        ..options
    };
    let (specific, _, error) = set
        .get_object_info_and_quorum(address.bucket, address.object, &options)
        .await;
    assert!(specific.delete_marker);
    assert_eq!(specific.version_id, latest.version_id);
    assert!(is_err_method_not_allowed(&error.unwrap()));
}

#[tokio::test]
async fn an_empty_object_returns_its_metadata_and_an_empty_reader() {
    let mut info = object_info();
    info.size = 0;
    info.parts.clear();
    let set = erasure_set_with_version(&info);
    let version = address(&info);
    let object = ObjectRef::new(version.bucket, version.object);
    let options = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        ..Default::default()
    };
    let mut opened = set
        .get_object_n_info(object, None, &::http::HeaderMap::new(), options)
        .await
        .unwrap();
    assert_eq!(opened.obj_info.version_id, info.version_id);
    assert_eq!(opened.obj_info.size, 0);
    let mut body = Vec::new();
    opened.reader.read_to_end(&mut body).await.unwrap();
    assert!(body.is_empty());
}

#[tokio::test]
async fn a_version_tag_update_advances_the_revision_and_remains_visible_on_read() {
    let mut info = object_info();
    let timestamp_key = tagging_timestamp_key();
    info.metadata
        .insert(timestamp_key.clone(), "2026-11-28T10:00:00.000000002Z".into());
    info.metadata
        .insert(xhttp::AMZ_OBJECT_TAGGING.into(), "state=draft".into());
    let set = erasure_set_with_version(&info);
    let address = address(&info);
    let incoming = "2026-11-28T10:00:00.000000001Z";
    let options = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        user_defined: HashMap::from([(timestamp_key.clone(), incoming.into())]),
        ..Default::default()
    };
    let updated = set
        .put_object_tags(address.bucket, address.object, "state=reviewed", options)
        .await
        .unwrap();
    assert_eq!(updated.mod_time, info.mod_time);
    assert_eq!(updated.user_defined[&timestamp_key], "2026-11-28T10:00:00.000000003Z");

    let options = ObjectOptions {
        version_id: info.version_id.clone(),
        ..Default::default()
    };
    let tags = set
        .get_object_tags(address.bucket, address.object, options)
        .await
        .unwrap();
    assert_eq!(
        tags.to_map(),
        HashMap::from([("state".to_owned(), "reviewed".to_owned())])
    );
}

#[tokio::test]
async fn a_delete_marker_refuses_tag_updates_for_latest_and_explicit_versions() {
    let mut info = object_info();
    info.deleted = true;
    let set = erasure_set_with_version(&info);
    let address = address(&info);
    let error = set
        .put_object_tags(
            address.bucket,
            address.object,
            "state=reviewed",
            ObjectOptions::default(),
        )
        .await
        .unwrap_err();
    assert!(is_err_object_not_found(&error));

    let options = ObjectOptions {
        version_id: info.version_id.clone(),
        ..Default::default()
    };
    let error = set
        .put_object_tags(address.bucket, address.object, "state=reviewed", options)
        .await
        .unwrap_err();
    assert!(is_err_method_not_allowed(&error));
}

#[tokio::test]
async fn a_metadata_copy_writes_a_new_reference_without_changing_the_old_version() {
    let mut info = object_info();
    info.metadata.insert("content-type".into(), "text/csv".into());
    info.metadata.insert("etag".into(), "etag-csv".into());
    let set = erasure_set_with_version(&info);
    let source = address(&info);
    let src_options = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        ..Default::default()
    };
    let mut src_info = set
        .get_object_info(source.bucket, source.object, src_options.clone())
        .await
        .unwrap();
    src_info.metadata_only = true;
    src_info.version_only = true;
    src_info
        .user_defined
        .insert("content-type".into(), "application/csv".into());
    let target = "33333333-3333-4333-8333-333333333333";
    let copied_at = Timestamp::from_secs_nanos(1_700_000_001, 0);
    let copied = set
        .copy_object(CopySpec {
            src_bucket: source.bucket,
            src_object: source.object,
            dst_bucket: source.bucket,
            dst_object: source.object,
            src_info,
            src_opts: src_options.clone(),
            dst_opts: ObjectOptions {
                versioned: true,
                version_id: target.into(),
                m_time: copied_at,
                ..Default::default()
            },
        })
        .await
        .unwrap();
    assert_eq!(copied.version_id, target);
    assert_eq!(copied.e_tag, "etag-csv");
    assert_eq!(copied.mod_time, copied_at);
    assert_eq!(copied.size, info.size);

    let old = set
        .get_object_info(source.bucket, source.object, src_options)
        .await
        .unwrap();
    assert_eq!(old.mod_time, info.mod_time);
    assert_eq!(old.content_type, "text/csv");
    let latest = set
        .get_object_info(
            source.bucket,
            source.object,
            ObjectOptions {
                versioned: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(latest.version_id, target);
    assert_eq!(latest.content_type, "application/csv");
}

#[tokio::test]
async fn a_configured_storage_class_parity_lowers_the_drives_a_metadata_read_waits_for() {
    let set = erasure_set_with_storage_class((0..4).map(|_| missing_version()).collect(), 1);

    let error = set
        .get_object_info("reports", "report.csv", ObjectOptions::default())
        .await
        .unwrap_err();
    assert!(is_err_object_not_found(&error), "{error:#}");
}

#[tokio::test]
async fn a_configured_parity_as_large_as_the_set_keeps_the_split_of_the_set() {
    let set = erasure_set_with_storage_class((0..4).map(|_| missing_version()).collect(), 4);

    let error = set
        .get_object_info("reports", "report.csv", ObjectOptions::default())
        .await
        .unwrap_err();
    assert!(is_err_object_not_found(&error), "{error:#}");
}

#[tokio::test]
async fn a_purge_no_target_has_confirmed_hides_a_marker_only_from_the_reader_that_names_it() {
    let mut marker = object_info();
    marker.deleted = true;
    marker.replication_state.version_purge_status_internal = replication::VERSION_PURGE_PENDING.to_string();
    let set = erasure_set_with_version(&marker);
    let address = address(&marker);

    let named = ObjectOptions {
        versioned: true,
        version_id: marker.version_id.clone(),
        ..Default::default()
    };
    let (hidden, _, error) = set
        .get_object_info_and_quorum(address.bucket, address.object, &named)
        .await;
    assert!(
        is_err_method_not_allowed(error.as_ref().unwrap()),
        "a version whose purge no target confirmed is not readable by name: {error:?}"
    );
    assert_eq!(hidden.version_purge_status, *replication::VERSION_PURGE_PENDING);
    assert_eq!(hidden.version_id, marker.version_id);

    let current = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let (hidden, quorum, error) = set
        .get_object_info_and_quorum(address.bucket, address.object, &current)
        .await;
    assert!(
        is_err_object_not_found(error.as_ref().unwrap()),
        "the read that names no version is answered by the marker itself, not by the purge guard: {error:?}"
    );
    assert_eq!(hidden.version_id, marker.version_id);
    assert_eq!(quorum, 3);
}

#[tokio::test]
async fn a_restore_of_an_object_the_drives_do_not_hold_fails_before_a_generation_is_read() {
    let set = erasure_set(vec![missing_version(), missing_version(), missing_version(), missing_version()]);
    let error = match set.read_restore_generation(&Ctx::background(), VersionRef { bucket: "reports", object: "report.csv", version_id: "" }).await {
        Ok(_) => panic!("a missing object has no restore generation"),
        Err(error) => error,
    };
    assert!(version_is_gone(&error), "the latest version of a missing object is reported as gone: {error}");
}

#[tokio::test]
async fn a_restore_naming_a_version_id_that_is_not_a_uuid_is_refused() {
    let set = erasure_set_with_version(&object_info());
    let error = match set.read_restore_generation(&Ctx::background(), VersionRef { bucket: "reports", object: "report.csv", version_id: "not-a-uuid" }).await {
        Ok(_) => panic!("a version id that is not a uuid selects no generation"),
        Err(error) => error,
    };
    assert!(s3lite_errkit::has(&error, &StorageError::FileVersionNotFound), "a malformed version id never selects a generation: {error}");
}

#[tokio::test]
async fn tags_of_an_object_the_drives_do_not_hold_are_reported_as_gone() {
    let set = erasure_set(vec![missing_version(), missing_version(), missing_version(), missing_version()]);
    let error = set.get_object_tags("reports", "report.csv", ObjectOptions::default()).await.unwrap_err();
    assert!(version_is_gone(&error), "the tags of a missing object are reported as missing: {error}");
}

#[tokio::test]
async fn a_range_outside_a_zero_byte_object_is_refused_before_the_reader_opens() {
    let mut info = object_info();
    info.size = 0;
    info.parts.clear();
    let set = erasure_set_with_version(&info);
    let version = address(&info);
    let object = ObjectRef::new(version.bucket, version.object);
    let options = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        ..Default::default()
    };
    let range = HTTPRangeSpec {
        is_suffix_length: false,
        start: 1,
        end: 5,
    };
    let error = match set.get_object_n_info(object, Some(&range), &::http::HeaderMap::new(), options).await {
        Ok(_) => panic!("a zero byte object has no range to read"),
        Err(error) => error,
    };
    assert!(s3lite_errkit::find::<_, InvalidRange>(&error).is_some(), "a zero byte object has no byte at offset 1: {error}");
}
