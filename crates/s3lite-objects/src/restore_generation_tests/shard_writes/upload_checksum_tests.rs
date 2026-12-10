use super::*;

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
