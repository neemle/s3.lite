use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn write_metadata_produces_an_xl2_file_that_reads_back() {
    let test_drive = drive("meta").await;
    let v1 = Uuid::new_v4().to_string();
    let file_info = version("photos/cat.jpg", &v1, 1_700_000_000);
    let want_dd = file_info.data_dir.clone();
    write(&test_drive, "photos/cat.jpg", file_info).await;

    let raw = std::fs::read(test_drive.path("bucket-a/photos/cat.jpg/xl.meta")).unwrap();
    assert_eq!(&raw[..4], b"XL2 ", "xl.meta starts with the v2 magic");

    let got = read(&test_drive, "photos/cat.jpg", "").await.unwrap();
    assert_eq!(got.version_id, v1);
    assert_eq!(got.data_dir, want_dd);
    assert_eq!(got.size, 1000);
    assert_eq!(got.volume, BUCKET);
    assert_eq!(got.name, "photos/cat.jpg");
    assert_eq!(got.mod_time.unix_nanos() / 1_000_000_000, 1_700_000_000);
    assert_eq!(got.metadata.get("etag").map(String::as_str), Some("0123456789abcdef"));
    assert_eq!(got.parts.len(), 1);
    assert_eq!(got.parts[0].size, 1000);
    assert!(got.is_latest);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn read_xl_returns_the_bytes_on_disk() {
    let test_drive = drive("readxl").await;
    write(&test_drive, "obj", version("obj", &Uuid::new_v4().to_string(), 1_700_000_000)).await;
    let raw = test_drive
        .api()
        .read_xl(&ctx(), BUCKET.into(), "obj".into(), false)
        .await
        .unwrap();
    assert_eq!(raw.buf.unwrap(), std::fs::read(test_drive.path("bucket-a/obj/xl.meta")).unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn metadata_only_reads_preserve_versions_and_skip_inline_payload() {
    let drive = drive("metadata-only").await;
    let older_id = Uuid::new_v4().to_string();
    let latest_id = Uuid::new_v4().to_string();
    write(&drive, "obj", version("obj", &older_id, 1_700_000_100)).await;
    let mut latest = version("obj", &latest_id, 1_700_000_200);
    let payload = vec![42; 1000];
    latest.set_inline_data();
    latest.data = Some(payload.clone());
    write(&drive, "obj", latest).await;

    let metadata = read(&drive, "obj", "").await.unwrap();
    assert_eq!(metadata.version_id, latest_id);
    assert!(metadata.data.as_deref().is_none_or(<[u8]>::is_empty));
    assert_eq!(metadata.num_versions, 2);
    assert_eq!(read(&drive, "obj", &older_id).await.unwrap().version_id, older_id);

    let loc = VersionLoc {
        origvolume: String::new(),
        path: StoragePath::new(BUCKET, "obj"),
        version_id: latest_id,
    };
    let options = ReadOptions { read_data: true, ..Default::default() };
    let data = drive.api().read_version(&ctx(), loc, options).await.unwrap().data;
    assert_eq!(data, Some(payload));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn several_versions_are_ordered_newest_first_and_individually_readable() {
    let test_drive = drive("multiver").await;
    let (oldest_id, middle_id, newest_id) = (
        Uuid::new_v4().to_string(),
        Uuid::new_v4().to_string(),
        Uuid::new_v4().to_string(),
    );
    write(&test_drive, "obj", version("obj", &oldest_id, 1_700_000_100)).await;
    write(&test_drive, "obj", version("obj", &newest_id, 1_700_000_300)).await;
    write(&test_drive, "obj", version("obj", &middle_id, 1_700_000_200)).await;

    let latest = read(&test_drive, "obj", "").await.unwrap();
    assert_eq!(
        latest.version_id, newest_id,
        "the newest ModTime is the latest version regardless of write order"
    );
    assert_eq!(latest.num_versions, 3);
    for (id, secs) in [(&oldest_id, 1_700_000_100), (&middle_id, 1_700_000_200), (&newest_id, 1_700_000_300)] {
        let file_info = read(&test_drive, "obj", id).await.unwrap();
        assert_eq!(
            (file_info.version_id.as_str(), file_info.mod_time.unix_nanos() / 1_000_000_000),
            (id.as_str(), secs)
        );
    }
    let error = read(&test_drive, "obj", &Uuid::new_v4().to_string()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileVersionNotFound), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_object_distinguishes_an_unspecified_version_from_a_missing_version() {
    let test_drive = drive("missing-version").await;
    let error = read(&test_drive, "absent", "").await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNotFound), "unspecified version on an absent object: {error:#}");
    let error = read(&test_drive, "absent", &Uuid::new_v4().to_string()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileVersionNotFound), "explicit version on an absent object: {error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_delete_marker_is_a_version_of_its_own() {
    let test_drive = drive("marker").await;
    let (test_new_v4, second_version_id) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    write(&test_drive, "obj", version("obj", &test_new_v4, 1_700_000_100)).await;
    let mut marker = FileInfo::default();
    marker.volume = BUCKET.into();
    marker.name = "obj".into();
    marker.version_id = second_version_id.clone();
    marker.deleted = true;
    marker.mod_time = Timestamp::from_secs_nanos(1_700_000_200, 0);
    write(&test_drive, "obj", marker).await;

    let latest = read(&test_drive, "obj", "").await.unwrap();
    assert!(latest.deleted, "the delete marker hides the object");
    assert_eq!(latest.version_id, second_version_id);
    let loc = VersionLoc {
        origvolume: String::new(),
        path: StoragePath::new(BUCKET, "obj"),
        version_id: second_version_id.clone(),
    };
    let marker_with_data = test_drive
        .api()
        .read_version(&ctx(), loc, ReadOptions { read_data: true, ..Default::default() })
        .await
        .unwrap();
    assert!(marker_with_data.deleted);
    assert!(marker_with_data.data.as_deref().is_none_or(<[u8]>::is_empty));
    assert!(!marker_with_data.inline_data(), "a payload-free delete marker has no inline-data metadata");
    assert!(
        !read(&test_drive, "obj", &test_new_v4).await.unwrap().deleted,
        "the older version is still readable by id"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_versions_rewrites_xl_meta_and_the_last_one_removes_the_object() {
    let test_drive = drive("delver").await;
    let (test_new_v4, second_version_id) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    let fa = version("obj", &test_new_v4, 1_700_000_100);
    let fb = version("obj", &second_version_id, 1_700_000_200);
    write(&test_drive, "obj", fa.clone()).await;
    write(&test_drive, "obj", fb.clone()).await;
    let before = std::fs::metadata(test_drive.path("bucket-a/obj/xl.meta")).unwrap().len();

    test_drive.api()
        .delete_version(&ctx(), StoragePath::new(BUCKET, "obj"), fb, del_opts())
        .await
        .unwrap();
    let latest = read(&test_drive, "obj", "").await.unwrap();
    assert_eq!(
        latest.version_id, test_new_v4,
        "after the newest is deleted the older one is the latest"
    );
    assert!(
        std::fs::metadata(test_drive.path("bucket-a/obj/xl.meta")).unwrap().len() < before,
        "xl.meta lost an entry"
    );

    test_drive.api()
        .delete_version(&ctx(), StoragePath::new(BUCKET, "obj"), fa, del_opts())
        .await
        .unwrap();
    assert!(
        !test_drive.path("bucket-a/obj").exists(),
        "the last version takes the object directory with it"
    );
    let error = read(&test_drive, "obj", "").await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNotFound), "{error:#}");
}
