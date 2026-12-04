use super::object_upload::{ETAG, hello_body};
use super::*;
use crate::internal::hash;
use s3lite_ports::ports::object::ObjectRef;
use s3lite_types::reloc::readers::new_put_obj_reader;
use std::io::Cursor;
use std::sync::Mutex;
use tokio::io::AsyncReadExt;

fn capture_repairs(set: &ErasureObjects) -> Arc<Mutex<Vec<PartialOperation>>> {
    let repairs = Arc::new(Mutex::new(Vec::new()));
    set.deps.heal.mrf_partial_op_hook.store(Some(Arc::new(Box::new({
        let repairs = repairs.clone();
        move |operation| repairs.lock().unwrap().push(operation)
    }))));
    repairs
}

#[tokio::test]
async fn a_speed_test_upload_does_not_queue_healing_for_an_offline_drive() {
    let mut disks: Vec<_> = (0..5).map(|_| missing_version()).collect();
    disks.push(None);
    let set = erasure_set(disks);
    let queued = capture_repairs(&set);
    let options = ObjectOptions {
        versioned: true,
        speedtest: true,
        ..Default::default()
    };

    let uploaded = set
        .put_object("reports", "speedtest/sample", &mut hello_body(), options.clone())
        .await
        .unwrap();
    let stored = set
        .get_object_info("reports", "speedtest/sample", options)
        .await
        .unwrap();
    assert_eq!(stored.version_id, uploaded.version_id);
    assert_eq!(stored.e_tag, ETAG);
    assert!(queued.lock().unwrap().is_empty());
}

#[tokio::test]
async fn put_persists_a_checksum_sent_as_a_request_header() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let mut body = hello_body();
    let kind = hash::CHECKSUM_CRC32_C;
    let mut expected = hash::new_checksum_from_data(kind, b"hello").unwrap();
    let mut headers = ::http::HeaderMap::new();
    headers.insert(
        ::http::HeaderName::from_bytes(kind.key().as_bytes()).unwrap(),
        expected.encoded.parse().unwrap(),
    );
    let raw_reader = body.raw_reader.as_ref().unwrap();
    raw_reader.add_checksum(&headers, None, false).unwrap();
    let options = ObjectOptions {
        versioned: true,
        want_checksum: raw_reader.checksum(),
        ..Default::default()
    };

    let uploaded = set
        .put_object("reports", "report.csv", &mut body, options)
        .await
        .unwrap();
    let snapshot = set
        .read_restore_generation(
            &Ctx::background(),
            VersionRef {
                bucket: "reports",
                object: "report.csv",
                version_id: &uploaded.version_id,
            },
        )
        .await
        .unwrap();
    assert_eq!(snapshot.fi.checksum, Some(expected.append_to(Vec::new(), None)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_streamed_upload_stores_its_checksum_and_reads_through_a_corrupt_shard() {
    let drives: Vec<_> = (0..4)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
        .collect();
    let set = erasure_set(
        drives
            .iter()
            .map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>))
            .collect(),
    );
    let data: Vec<_> = (0..48 * 1024).map(|offset| (offset % 251) as u8).collect();
    let source = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(data.clone())))),
        hash::Options {
            size: data.len() as i64,
            actual_size: data.len() as i64,
            ..Default::default()
        },
    )
    .unwrap();
    let algorithm = hash::CHECKSUM_CRC32_C;
    source.add_server_side_checksum_hasher(algorithm);
    let options = ObjectOptions {
        versioned: true,
        want_server_side_checksum_type: algorithm,
        user_defined: HashMap::from([(xhttp::AMZ_STORAGE_CLASS.into(), "STANDARD".into())]),
        ..Default::default()
    };
    let uploaded = set
        .put_object(
            "reports",
            "report.csv",
            &mut new_put_obj_reader(Arc::new(source)),
            options,
        )
        .await
        .unwrap();
    assert_eq!(uploaded.size, data.len() as i64);
    assert!(!uploaded.user_defined.contains_key(xhttp::AMZ_STORAGE_CLASS));
    assert!(drives.iter().all(|drive| drive.staged_file_count() == 0));
    let file = set
        .read_restore_generation(
            &Ctx::background(),
            VersionRef {
                bucket: "reports",
                object: "report.csv",
                version_id: &uploaded.version_id,
            },
        )
        .await
        .unwrap()
        .fi;
    assert!(!file.inline_data());
    let mut expected = hash::new_checksum_from_data(algorithm, &data).unwrap();
    assert_eq!(file.checksum, Some(expected.append_to(Vec::new(), None)));

    let repairs = capture_repairs(&set);
    for (drive, index) in drives.iter().zip(&file.erasure.distribution) {
        if *index <= file.erasure.data_blocks {
            drive.corrupt_part("reports", "report.csv");
        }
    }
    let mut opened = set
        .get_object_n_info(
            ObjectRef::new("reports", "report.csv"),
            None,
            &::http::HeaderMap::new(),
            ObjectOptions {
                versioned: true,
                version_id: uploaded.version_id.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let mut recovered = Vec::new();
    opened.reader.read_to_end(&mut recovered).await.unwrap();
    assert_eq!(recovered, data);
    opened.close().unwrap();
    {
        let repairs = repairs.lock().unwrap();
        let [repair] = repairs.as_slice() else {
            panic!("one bitrot scan")
        };
        assert!(repair.bitrot_scan);
        assert_eq!(repair.version_id, uploaded.version_id);
    }

    let parity = file
        .erasure
        .distribution
        .iter()
        .position(|index| *index > file.erasure.data_blocks)
        .unwrap();
    drives[parity].corrupt_part("reports", "report.csv");
    let mut unreadable = set
        .get_object_n_info(
            ObjectRef::new("reports", "report.csv"),
            None,
            &::http::HeaderMap::new(),
            ObjectOptions {
                versioned: true,
                version_id: uploaded.version_id,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let mut incomplete = Vec::new();
    let failure = unreadable.reader.read_to_end(&mut incomplete).await.unwrap_err();
    let failure = crate::prelude::Error::new(failure);
    assert!(is_err_read_quorum(&failure), "{failure:#}");
    assert!(incomplete.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unknown_length_body_is_streamed_and_gets_the_size_written() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let source = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(b"hello")))),
        hash::Options {
            size: -1,
            actual_size: -1,
            ..Default::default()
        },
    )
    .unwrap();
    let mut reader = new_put_obj_reader(Arc::new(source));
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let uploaded = set
        .put_object("reports", "report.csv", &mut reader, options)
        .await
        .unwrap();
    assert_eq!(uploaded.size, 5);
    let stored = set
        .get_object_info(
            "reports",
            "report.csv",
            ObjectOptions {
                versioned: true,
                version_id: uploaded.version_id,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(stored.parts[0].actual_size, 5);
}

#[tokio::test]
async fn if_match_requires_an_existing_version_and_if_none_match_can_create_one() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let conditional = ObjectOptions {
        versioned: true,
        has_if_match: true,
        check_precond_fn: Some(Arc::new(|_| {
            panic!("a condition on the stored ETag requires a stored object")
        })),
        ..Default::default()
    };
    let error = set
        .put_object("reports", "report.csv", &mut hello_body(), conditional.clone())
        .await
        .unwrap_err();
    assert!(is_err_object_not_found(&error), "{error:#}");

    let create = ObjectOptions {
        has_if_match: false,
        ..conditional
    };
    let uploaded = set
        .put_object("reports", "report.csv", &mut hello_body(), create)
        .await
        .unwrap();
    assert_eq!(uploaded.e_tag, ETAG);
}

#[tokio::test]
async fn put_persists_the_client_checksum_from_the_body_trailer() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let mut body = hello_body();
    let kind = hash::CHECKSUM_CRC32_C;
    let expected = hash::new_checksum_from_data(kind, b"hello").unwrap();
    let mut headers = ::http::HeaderMap::new();
    headers.insert(xhttp::AMZ_TRAILER, kind.key().parse().unwrap());
    let mut trailer = ::http::HeaderMap::new();
    trailer.insert(
        ::http::HeaderName::from_bytes(kind.key().as_bytes()).unwrap(),
        expected.encoded.parse().unwrap(),
    );
    let raw_reader = body.raw_reader.as_ref().unwrap();
    raw_reader
        .add_checksum(&headers, Some(Arc::new(Mutex::new(trailer))), false)
        .unwrap();
    let wanted = hash::get_content_checksum(&headers).unwrap().unwrap();
    assert!(wanted.type_.trailing());
    let options = ObjectOptions {
        versioned: true,
        want_checksum: Some(wanted),
        ..Default::default()
    };
    let uploaded = set
        .put_object("reports", "report.csv", &mut body, options)
        .await
        .unwrap();
    let snapshot = set
        .read_restore_generation(
            &Ctx::background(),
            VersionRef {
                bucket: "reports",
                object: "report.csv",
                version_id: &uploaded.version_id,
            },
        )
        .await
        .unwrap();
    let mut expected = expected;
    expected.type_ |= hash::CHECKSUM_TRAILING;
    assert_eq!(snapshot.fi.checksum, Some(expected.append_to(Vec::new(), None)));
}

#[tokio::test]
async fn an_upload_shorter_than_its_content_length_leaves_no_object() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let source = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(b"hello")))),
        hash::Options {
            size: 6,
            actual_size: 6,
            ..Default::default()
        },
    )
    .unwrap();
    let mut body = new_put_obj_reader(Arc::new(source));
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let error = set
        .put_object("reports", "report.csv", &mut body, options.clone())
        .await
        .unwrap_err();
    assert!(error.downcast_ref::<IncompleteBody>().is_some(), "{error:#}");
    let absent = set.get_object_info("reports", "report.csv", options).await.unwrap_err();
    assert!(is_err_object_not_found(&absent), "{absent:#}");
}

#[tokio::test]
async fn a_successful_upload_with_an_offline_drive_uses_extra_parity_and_queues_healing() {
    let mut disks: Vec<_> = (0..5).map(|_| missing_version()).collect();
    disks.push(None);
    let set = erasure_set(disks);
    let queue = capture_repairs(&set);
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let written = set
        .put_object("reports", "report.csv", &mut hello_body(), options.clone())
        .await
        .unwrap();
    assert_eq!(written.parity_blocks, 3);
    assert_eq!(written.data_blocks, 3);
    assert_eq!(written.user_defined[S3LITE_ERASURE_UPGRADED], "2->3");
    {
        let queue = queue.lock().unwrap();
        let [recovery] = queue.as_slice() else {
            panic!("one recovery queued for the degraded upload")
        };
        assert_eq!(recovery.version_id, written.version_id);
        assert_eq!(recovery.bucket, "reports");
        assert_eq!(recovery.object, "report.csv");
    }
    let stored = set.get_object_info("reports", "report.csv", options).await.unwrap();
    assert_eq!(stored.version_id, written.version_id);
    assert_eq!(stored.e_tag, ETAG);
}

#[tokio::test]
async fn losing_commit_quorum_rolls_back_the_new_version_and_keeps_the_old_one() {
    let earlier = object_info();
    let drives: Vec<_> = (0..4).map(|index| drive_with(earlier.clone(), index)).collect();
    let set = erasure_set(
        drives
            .iter()
            .map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>))
            .collect(),
    );
    drives[0].fail_next_write();
    drives[1].fail_next_write();
    let attempted = "26fceb32-f0e7-4c84-8bbe-2bd5266d5570";
    let options = ObjectOptions {
        versioned: true,
        version_id: attempted.into(),
        ..Default::default()
    };
    let error = set
        .put_object("reports", "report.csv", &mut hello_body(), options)
        .await
        .unwrap_err();
    assert!(is_err_write_quorum(&error), "{error:#}");
    for drive in &drives {
        let raw = drive
            .read_xl(&Ctx::background(), "reports".into(), "report.csv".into(), false)
            .await
            .unwrap();
        let mut versions = XlMetaV2::default();
        versions.load(&raw.buf.unwrap()).unwrap();
        let surviving = versions.list_versions("reports", "report.csv", false).unwrap();
        assert_eq!(surviving.len(), 1);
        assert_eq!(surviving[0].version_id, earlier.version_id);
        assert_eq!(surviving[0].mod_time, earlier.mod_time);
    }
}

#[tokio::test]
async fn an_unversioned_empty_upload_stores_a_readable_null_version() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    lifecycle_policy::install(&set, None);
    let empty_etag = "d41d8cd98f00b204e9800998ecf8427e";
    let body = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(b"")))),
        hash::Options {
            size: 0,
            actual_size: 0,
            md5_hex: empty_etag.into(),
            ..Default::default()
        },
    )
    .unwrap();
    let object = ObjectRef::new("reports", "report.csv");
    let written = set
        .put_object(
            object.bucket,
            object.object,
            &mut new_put_obj_reader(Arc::new(body)),
            ObjectOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(written.e_tag, empty_etag);
    assert!(written.version_id.is_empty());
    let mut opened = set
        .get_object_n_info(object, None, &::http::HeaderMap::new(), ObjectOptions::default())
        .await
        .unwrap();
    let mut bytes = Vec::new();
    opened.reader.read_to_end(&mut bytes).await.unwrap();
    assert!(bytes.is_empty());
    assert_eq!(opened.obj_info.e_tag, empty_etag);
}

#[tokio::test]
async fn an_overwrite_guard_preserves_the_named_version_under_legal_hold() {
    let mut info = object_info();
    info.metadata.insert(legal_hold_key(), "ON".into());
    let set = erasure_set_with_version(&info);
    let options = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        refuse_locked_overwrite: true,
        ..Default::default()
    };
    let error = set
        .put_object("reports", "report.csv", &mut hello_body(), options.clone())
        .await
        .unwrap_err();
    let protected = error.downcast_ref::<ObjectLocked>().expect("protected version");
    assert_eq!(protected.version_id, info.version_id);
    let stored = set.get_object_info("reports", "report.csv", options).await.unwrap();
    assert_eq!(stored.mod_time, info.mod_time);
    assert_eq!(stored.user_defined[&legal_hold_key()], "ON");
}

#[tokio::test]
async fn capacity_optimization_keeps_configured_parity_while_system_objects_use_maximum_parity() {
    use crate::internal::config::{self, storageclass};

    let mut disks: Vec<_> = (0..5).map(|_| missing_version()).collect();
    disks.push(None);
    let set = erasure_set(disks);
    let mut settings = config::KVS::default();
    settings.set("standard", "EC:2");
    settings.set("optimize", "capacity");
    set.deps.app.cells.cfg.storage_class.set(storageclass::lookup_config(&settings, 6).unwrap());

    let options = ObjectOptions { versioned: true, ..Default::default() };
    let user_object = set.put_object("reports", "report.csv", &mut hello_body(), options).await.unwrap();
    assert_eq!((user_object.data_blocks, user_object.parity_blocks), (4, 2));
    assert!(!user_object.user_defined.contains_key(S3LITE_ERASURE_UPGRADED));
    let system = ObjectOptions { max_parity: true, ..Default::default() };
    let config_object = set.put_object(set.sys().meta(), "config/test.json", &mut hello_body(), system)
        .await.unwrap();
    assert_eq!((config_object.data_blocks, config_object.parity_blocks), (3, 3));
}

#[tokio::test]
async fn a_storage_set_with_half_its_drives_offline_rejects_an_upload() {
    let first = Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound)));
    let last = Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound)));
    let set = erasure_set(vec![Some(first.clone()), None, None, Some(last.clone())]);
    let error = set.put_object("reports", "report.csv", &mut hello_body(), ObjectOptions::default())
        .await.unwrap_err();
    assert!(is_err_write_quorum(&error), "{error:#}");
    for drive in [first, last] {
        assert_eq!(drive.staged_file_count(), 0);
        let error = drive.read_xl(&Ctx::background(), "reports".into(), "report.csv".into(), false).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &StorageError::FileNotFound));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_flushing_failure_that_loses_shard_quorum_removes_the_staged_upload() {
    let drives: Vec<_> = (0..4).map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound)))).collect();
    let set = erasure_set(drives.iter().map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>)).collect());
    drives[0].fail_next_shard_write();
    drives[1].fail_next_shard_write();
    let data = vec![b'r'; 48 * 1024];
    let length = data.len() as i64;
    let source = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(data)))),
        hash::Options { size: length, actual_size: length, ..Default::default() },
    ).unwrap();
    let options = ObjectOptions { versioned: true, ..Default::default() };
    let error = set.put_object("reports", "report.csv", &mut new_put_obj_reader(Arc::new(source)), options.clone())
        .await.unwrap_err();
    assert!(is_err_write_quorum(&error), "{error:#}");
    assert!(drives.iter().all(|drive| drive.staged_file_count() == 0));
    let absent = set.get_object_info("reports", "report.csv", options).await.unwrap_err();
    assert!(is_err_object_not_found(&absent), "{absent:#}");
}

#[tokio::test]
async fn an_empty_upload_refused_by_the_read_precondition_never_opens_a_reader() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    lifecycle_policy::install(&set, None);
    let empty_etag = "d41d8cd98f00b204e9800998ecf8427e";
    let body = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(b"")))),
        hash::Options {
            size: 0,
            actual_size: 0,
            md5_hex: empty_etag.into(),
            ..Default::default()
        },
    )
    .unwrap();
    let object = ObjectRef::new("reports", "empty.csv");
    let written = set
        .put_object(object.bucket, object.object, &mut new_put_obj_reader(Arc::new(body)), ObjectOptions::default())
        .await
        .unwrap();
    assert_eq!(written.size, 0, "an object of no bytes");

    let denied = ObjectOptions {
        check_precond_fn: Some(Arc::new(move |info| Box::pin(async move { info.e_tag == empty_etag }))),
        ..Default::default()
    };
    let error = match set.get_object_n_info(object, None, &::http::HeaderMap::new(), denied).await {
        Ok(_) => panic!("the precondition must refuse the read"),
        Err(error) => error,
    };

    assert!(error.downcast_ref::<PreConditionFailed>().is_some(), "a zero byte object is refused by its precondition before any reader is built: {error:#}");
}
