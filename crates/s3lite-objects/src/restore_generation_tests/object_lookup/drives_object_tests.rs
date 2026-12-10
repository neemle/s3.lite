use super::*;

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
