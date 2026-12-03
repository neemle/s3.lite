use super::*;
use s3lite_ports::ports::object::{CopySpec, ObjectRef};
use crate::restore_generation_tests::object_upload::hello_body;
use tokio::io::AsyncReadExt;

#[tokio::test]
async fn a_listing_read_reports_absence_only_with_definitive_answers_from_every_drive() {
    let missing = erasure_set((0..4).map(|_| missing_version()).collect());
    let (info, absent) = missing.read_listing_file_info("reports", "missing.csv").await.unwrap();
    assert!(absent);
    assert!(!info.is_valid());

    let degraded = erasure_set(vec![missing_version(), missing_version(), missing_version(), None]);
    let error = degraded
        .read_listing_file_info("reports", "missing.csv")
        .await
        .unwrap_err();
    assert!(is_err_read_quorum(&error), "{error:#}");
}

#[tokio::test]
async fn listing_reads_return_the_latest_marker_and_preserve_minority_metadata() {
    let mut marker = object_info();
    marker.deleted = true;
    let set = erasure_set_with_version(&marker);
    let source = address(&marker);
    let (info, absent) = set.read_listing_file_info(source.bucket, source.object).await.unwrap();
    assert!(!absent);
    assert!(info.deleted);
    assert_eq!(info.version_id, marker.version_id);

    let info = object_info();
    let survivor = drive_with(info.clone(), 0);
    let set = erasure_set(vec![Some(survivor.clone()), missing_version(), missing_version(), None]);
    let error = set
        .read_listing_file_info(source.bucket, source.object)
        .await
        .unwrap_err();
    assert!(is_err_read_quorum(&error), "{error:#}");
    let options = ObjectOptions {
        version_id: info.version_id,
        ..Default::default()
    };
    let ctx = Ctx::background();
    let raw = survivor
        .read_xl(&ctx, source.bucket.into(), source.object.into(), false)
        .await
        .unwrap();
    let stored = get_file_info(
        raw.buf.as_deref().unwrap(),
        source.bucket,
        source.object,
        &options.version_id,
        FileInfoOpts::default(),
    )
    .unwrap();
    assert_eq!(stored.version_id, options.version_id);
}

#[tokio::test]
async fn a_fast_head_of_inline_data_uses_a_quorum_while_the_last_drive_is_still_reading() {
    use std::time::Duration;

    let slow = Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound)));
    let set = erasure_set(vec![
        missing_version(),
        missing_version(),
        missing_version(),
        Some(slow.clone()),
    ]);
    let options = ObjectOptions {
        fast_get_obj_info: true,
        versioned: true,
        ..Default::default()
    };
    let uploaded = set
        .put_object(
            "reports",
            "report.csv",
            &mut object_upload::hello_body(),
            options.clone(),
        )
        .await
        .unwrap();
    let pending = slow.pause_next_read();
    let _release = scopeguard::guard(pending, |read| read.notify_one());
    let metadata = tokio::time::timeout(
        Duration::from_secs(3),
        set.get_object_info("reports", "report.csv", options),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(metadata.version_id, uploaded.version_id);
    assert_eq!(metadata.size, uploaded.size);
}

#[tokio::test]
async fn reading_a_version_with_one_missing_metadata_copy_queues_that_version_for_repair() {
    use std::{sync::Mutex, time::Duration};

    let info = object_info();
    let set = erasure_set(vec![
        Some(drive_with(info.clone(), 0)),
        Some(drive_with(info.clone(), 1)),
        Some(drive_with(info.clone(), 2)),
        missing_version(),
    ]);
    let (send, receive) = tokio::sync::oneshot::channel();
    let send = Mutex::new(Some(send));
    set.deps
        .heal
        .mrf_partial_op_hook
        .store(Some(Arc::new(Box::new(move |repair| {
            assert!(send.lock().unwrap().take().unwrap().send(repair).is_ok());
        }))));
    let options = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        ..Default::default()
    };

    let read = set.get_object_info("reports", "report.csv", options).await.unwrap();
    assert_eq!(read.version_id, info.version_id);
    let repaired = tokio::time::timeout(Duration::from_secs(2), receive)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(repaired.bucket, "reports");
    assert_eq!(repaired.object, "report.csv");
    assert_eq!(repaired.version_id, info.version_id);
}

#[tokio::test]
async fn a_fast_missing_version_read_does_not_delete_an_unanswered_minority_copy() {
    use std::time::Duration;

    let info = object_info();
    let slow = drive_with(info.clone(), 3);
    let pending = slow.pause_next_read();
    let release = scopeguard::guard(pending, |read| read.notify_one());
    let set = erasure_set(vec![
        missing_version(),
        missing_version(),
        missing_version(),
        Some(slow.clone()),
    ]);
    let options = ObjectOptions {
        version_id: info.version_id.clone(),
        fast_get_obj_info: true,
        versioned: true,
        ..Default::default()
    };
    let error = tokio::time::timeout(
        Duration::from_secs(3),
        set.get_object_info("reports", "report.csv", options),
    )
    .await
    .unwrap()
    .unwrap_err();
    assert!(is_err_version_not_found(&error), "{error:#}");
    drop(release);
    let saved = slow
        .read_xl(&Ctx::background(), "reports".into(), "report.csv".into(), false)
        .await
        .unwrap();
    assert!(!saved.buf.unwrap().is_empty());
}

#[tokio::test]
async fn conflicting_reads_and_copies_time_out_under_a_held_write_lock() {
    use s3lite_kernel::domain::kernel::dynamic_timeouts::new_dynamic_timeout;
    use std::time::Duration;

    let info = object_info();
    let mut set = erasure_set_with_version(&info);
    Arc::get_mut(&mut set.deps).unwrap().operation_timeout =
        new_dynamic_timeout(Duration::from_millis(25), Duration::from_millis(10));
    let object = ObjectRef::new("reports", "report.csv");
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let ctx = Ctx::background();
    let lock = set.new_ns_lock(object.bucket, object.object);
    let held = lock.get_lock(&ctx, &set.deps.operation_timeout).await.unwrap();
    let release = scopeguard::guard((lock, held), |(lock, held)| lock.unlock_exclusive(held));
    let (_, error) = set
        .get_object_info_full(object.bucket, object.object, options.clone())
        .await;
    assert!(error.unwrap().downcast_ref::<OperationTimedOut>().is_some());
    let error = set
        .get_object_n_info(object, None, &::http::HeaderMap::new(), options.clone())
        .await
        .err()
        .unwrap();
    assert!(error.downcast_ref::<OperationTimedOut>().is_some());

    let lookup = ObjectOptions {
        no_lock: true,
        ..options.clone()
    };
    let mut src_info = set.get_object_info(object.bucket, object.object, lookup).await.unwrap();
    src_info.metadata_only = true;
    let error = set
        .copy_object(CopySpec {
            src_bucket: object.bucket,
            src_object: object.object,
            dst_bucket: object.bucket,
            dst_object: object.object,
            src_info,
            src_opts: options.clone(),
            dst_opts: options.clone(),
        })
        .await
        .unwrap_err();
    assert!(error.downcast_ref::<OperationTimedOut>().is_some());

    drop(release);
    let current = set
        .get_object_info(object.bucket, object.object, options)
        .await
        .unwrap();
    assert_eq!(current.mod_time, info.mod_time);
    assert_eq!(current.version_id, info.version_id);
}

#[tokio::test]
async fn a_get_of_a_delete_marker_returns_its_metadata_with_the_method_error() {
    let mut info = object_info();
    info.deleted = true;
    let set = erasure_set_with_version(&info);
    let options = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        ..Default::default()
    };
    let error = set
        .get_object_n_info(
            ObjectRef::new("reports", "report.csv"),
            None,
            &::http::HeaderMap::new(),
            options,
        )
        .await
        .err()
        .unwrap();
    assert!(is_err_method_not_allowed(&error));
    let marker = object_info_of_err(&error).unwrap();
    assert!(marker.delete_marker);
    assert_eq!(marker.version_id, info.version_id);
    assert_eq!(marker.mod_time, info.mod_time);
}

#[tokio::test]
async fn a_zero_byte_customer_encrypted_object_requires_the_correct_supplied_key() {
    use crate::internal::crypto::{self, Type as _};
    use base64::{Engine as _, engine::general_purpose::STANDARD};

    let object = ObjectRef::new("reports", "report.csv");
    let client_key = [5u8; 32];
    let wrong_key = [9u8; 32];
    let mut info = object_info();
    info.size = 0;
    info.parts.clear();
    let key = crypto::generate_key(&client_key, None);
    let sealed = key.seal(
        &client_key,
        crypto::generate_iv(None),
        &crypto::SSEC.string(),
        crypto::ObjectPath {
            bucket: object.bucket,
            object: object.object,
        },
    );
    info.metadata = crypto::SSEC.create_metadata(None, &sealed);
    let set = erasure_set_with_version(&info);
    let options = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        ..Default::default()
    };
    let headers = |key: &[u8; 32], checksum: &'static str| {
        let name = |header: &str| ::http::HeaderName::from_bytes(header.as_bytes()).unwrap();
        let mut headers = ::http::HeaderMap::new();
        headers.insert(
            name(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM),
            ::http::HeaderValue::from_static("AES256"),
        );
        headers.insert(
            name(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY),
            STANDARD.encode(key).parse().unwrap(),
        );
        headers.insert(
            name(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5),
            ::http::HeaderValue::from_static(checksum),
        );
        headers
    };

    let wrong = headers(&wrong_key, "SCY5xzBvyA28HDOoR/qKFA==");
    let error = set
        .get_object_n_info(object, None, &wrong, options.clone())
        .await
        .err()
        .unwrap();
    assert!(
        s3lite_errkit::has(&error, &crypto::SseError::SecretKeyMismatch),
        "{error:#}"
    );
    let right = headers(&client_key, "AySEl1S2wPAexPw5yRqWMQ==");
    let mut opened = set.get_object_n_info(object, None, &right, options).await.unwrap();
    assert_eq!(opened.obj_info.version_id, info.version_id);
    let mut bytes = Vec::new();
    opened.reader.read_to_end(&mut bytes).await.unwrap();
    assert!(bytes.is_empty());
}

#[tokio::test]
async fn a_listing_ignores_torn_metadata_when_other_copies_agree_on_the_version() {
    let info = object_info();
    let good = drive_with(info.clone(), 0);
    let raw = good
        .read_xl(&Ctx::background(), "reports".into(), "report.csv".into(), true)
        .await
        .unwrap();
    let mut torn = raw.buf.unwrap();
    torn.truncate(torn.len() / 2);
    let damaged = Arc::new(drive::MetadataDrive::new(Ok(torn)));
    let set = erasure_set(vec![
        Some(good),
        Some(damaged),
        Some(drive_with(info.clone(), 2)),
        Some(drive_with(info.clone(), 3)),
    ]);
    let (selected, absent) = set.read_listing_file_info("reports", "report.csv").await.unwrap();
    assert!(!absent);
    assert_eq!(selected.version_id, info.version_id);
    assert_eq!(selected.mod_time, info.mod_time);
}

#[tokio::test]
async fn a_named_read_cleans_up_a_failed_write_after_all_other_drives_confirm_absence() {
    let info = object_info();
    let leftover = drive_with(info.clone(), 0);
    let set = erasure_set(vec![
        Some(leftover.clone()),
        missing_version(),
        missing_version(),
        missing_version(),
    ]);
    let options = ObjectOptions {
        version_id: info.version_id.clone(),
        versioned: true,
        ..Default::default()
    };
    let error = set.get_object_info("reports", "report.csv", options).await.unwrap_err();
    assert!(is_err_version_not_found(&error), "{error:#}");

    let path = s3lite_ports::ports::storage::VersionLoc {
        path: s3lite_ports::ports::storage::StoragePath::new("reports", "report.csv"),
        version_id: info.version_id,
        ..Default::default()
    };
    let deleted = leftover
        .read_version(&Ctx::background(), path, ReadOptions::default())
        .await
        .unwrap_err();
    assert!(
        s3lite_errkit::has(&deleted, &StorageError::FileVersionNotFound),
        "{deleted:#}"
    );
}

#[tokio::test]
async fn a_listing_read_refuses_a_set_that_does_not_hand_out_its_configured_drives() {
    let info = object_info();
    let short = ErasureObjects {
        set_drive_count: 5,
        ..erasure_set_with_version(&info)
    };
    let error = short
        .read_listing_file_info("reports", "report.csv")
        .await
        .unwrap_err();
    assert!(
        is_err_read_quorum(&error),
        "four slots cannot answer for a set configured with five: {error:#}"
    );

    let empty = ErasureObjects {
        set_drive_count: 0,
        ..erasure_set(Vec::new())
    };
    let error = empty
        .read_listing_file_info("reports", "report.csv")
        .await
        .unwrap_err();
    assert!(is_err_read_quorum(&error), "a set without drives proves nothing: {error:#}");
}

#[tokio::test]
async fn a_listing_read_refuses_metadata_that_names_another_number_of_drives() {
    let info = object_info();
    let set = erasure_set(vec![
        Some(drive_with(info.clone(), 0)),
        Some(drive_with(info.clone(), 1)),
        Some(drive_with(info.clone(), 2)),
        Some(drive_with(info.clone(), 3)),
        missing_version(),
    ]);
    let error = set
        .read_listing_file_info("reports", "report.csv")
        .await
        .unwrap_err();
    assert!(
        is_err_read_quorum(&error),
        "the object names a four-drive layout, this set has five slots: {error:#}"
    );
}

#[tokio::test]
async fn a_read_that_found_an_offline_drive_does_not_queue_the_object_for_repair() {
    use std::{sync::Mutex, time::Duration};

    let info = object_info();
    let offline = Arc::new(drive::MetadataDrive::new(Err(StorageError::DiskNotFound)));
    let set = erasure_set(vec![
        Some(drive_with(info.clone(), 0)),
        Some(drive_with(info.clone(), 1)),
        Some(drive_with(info.clone(), 2)),
        Some(offline as Arc<dyn StorageAPI>),
    ]);
    let (send, receive) = tokio::sync::oneshot::channel();
    let send = Mutex::new(Some(send));
    set.deps
        .heal
        .mrf_partial_op_hook
        .store(Some(Arc::new(Box::new(move |repair| {
            let _ = send.lock().unwrap().take().unwrap().send(repair);
        }))));
    let options = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        ..Default::default()
    };

    let read = tokio::time::timeout(
        Duration::from_secs(3),
        set.get_object_info("reports", "report.csv", options),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(read.version_id, info.version_id);
    let queued = tokio::time::timeout(Duration::from_millis(300), receive).await;
    assert!(queued.is_err(), "a drive that is not there may not queue the object for repair");
}

#[tokio::test]
async fn a_fast_lookup_of_an_absent_object_concludes_from_the_missing_file_answers() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let options = ObjectOptions {
        fast_get_obj_info: true,
        ..Default::default()
    };

    let error = set.get_object_info("reports", "report.csv", options).await.unwrap_err();
    assert!(is_err_object_not_found(&error), "{error:#}");
}

#[tokio::test]
async fn a_metadata_read_refused_by_most_drives_fails_the_quorum_of_the_lookup() {
    let info = object_info();
    let faulty: Vec<_> = (0..3)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FaultyDisk))))
        .collect();
    let set = erasure_set(vec![
        Some(drive_with(info.clone(), 0)),
        Some(faulty[0].clone() as Arc<dyn StorageAPI>),
        Some(faulty[1].clone() as Arc<dyn StorageAPI>),
        Some(faulty[2].clone() as Arc<dyn StorageAPI>),
    ]);
    let options = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        ..Default::default()
    };

    let error = set.get_object_info("reports", "report.csv", options).await.unwrap_err();
    assert!(is_err_read_quorum(&error), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_get_decodes_around_a_drive_that_lost_its_metadata_copy() {
    let drives: Vec<_> = (0..4)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
        .collect();
    let set = erasure_set(
        drives.iter().map(|disk| Some(disk.clone() as Arc<dyn StorageAPI>)).collect(),
    );
    let committed = set
        .put_object(
            "reports",
            "report.csv",
            &mut hello_body(),
            ObjectOptions { versioned: true, ..Default::default() },
        )
        .await
        .unwrap();
    drives[1].lose_object("reports", "report.csv");

    let mut stream = set
        .get_object_n_info(
            ObjectRef::new("reports", "report.csv"),
            None,
            &::http::HeaderMap::new(),
            ObjectOptions { versioned: true, version_id: committed.version_id, ..Default::default() },
        )
        .await
        .unwrap();
    let mut body = Vec::new();
    stream.reader.read_to_end(&mut body).await.unwrap();
    assert_eq!(body, b"hello", "the parity of the three remaining copies rebuilds the body");
}

#[tokio::test]
async fn a_listing_read_refuses_copies_that_disagree_about_the_part_they_hold() {
    let info = object_info();
    let error = diverging_part_copies(&info)
        .read_listing_file_info("reports", "report.csv")
        .await
        .unwrap_err();
    assert!(
        is_err_read_quorum(&error),
        "four drives agree on the parity, no two agree on the part: {error:#}"
    );
}
