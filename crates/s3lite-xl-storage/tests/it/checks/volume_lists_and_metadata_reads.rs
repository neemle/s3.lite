use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn renaming_to_a_directory_that_has_content_or_from_a_missing_place_fails_typed() {
    let drive = bucket_drive("renamefail").await;
    drive.api().write_all(&ctx(), BUCKET.into(), "src/f".into(), b"x".to_vec()).await.unwrap();
    drive.api().write_all(&ctx(), BUCKET.into(), "dst/g".into(), b"x".to_vec()).await.unwrap();
    let error = drive.api().rename_file(&ctx(), mv(BUCKET, "src/", BUCKET, "dst/")).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileAccessDenied), "{error:#}");
    let error = drive.api().rename_file(&ctx(), mv(BUCKET, "nothing", BUCKET, "else")).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNotFound), "{error:#}");
    let error = drive.api().rename_file(&ctx(), mv("ghost-volume", "a", BUCKET, "b")).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::VolumeNotFound), "{error:#}");
    let error = drive.api().rename_file(&ctx(), mv(BUCKET, "a", "ghost-volume", "b")).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::VolumeNotFound), "{error:#}");
    let long = "n".repeat(300);
    let error = drive.api().rename_file(&ctx(), mv(BUCKET, "src/f", BUCKET, &long)).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNameTooLong), "{error:#}");
    let error = drive.api().rename_file(&ctx(), mv(BUCKET, &long, BUCKET, "x")).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNameTooLong), "{error:#}");
    let error = drive.api().rename_file(&ctx(), mv(BUCKET, "src/f", BUCKET, "src/f/below")).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileAccessDenied), "below a file: {error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn renaming_a_part_refuses_directories_and_tells_a_missing_upload() {
    let drive = bucket_drive("renamepart").await;
    let error = drive.api().rename_part(&ctx(), mv(BUCKET, "up/", BUCKET, "x"), Vec::new(), String::new()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileAccessDenied), "{error:#}");
    let error = drive.api().rename_part(&ctx(), mv(BUCKET, "x", BUCKET, "up/"), Vec::new(), String::new()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileAccessDenied), "{error:#}");
    let error = drive.api().rename_part(&ctx(), mv(BUCKET, "missing/part.1", BUCKET, "up/part.1"), Vec::new(), String::new()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &PeerError::UploadIDNotFound), "{error:#}");
    let long = "n".repeat(300);
    let error = drive.api().rename_part(&ctx(), mv(BUCKET, &long, BUCKET, "x"), Vec::new(), String::new()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNameTooLong), "{error:#}");
    let error = drive.api().rename_part(&ctx(), mv(BUCKET, "x", BUCKET, &long), Vec::new(), String::new()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNameTooLong), "{error:#}");
    let error = drive.api().rename_part(&ctx(), mv(BUCKET, "x", BUCKET, "y"), Vec::new(), long).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNameTooLong), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_part_whose_metadata_cannot_be_written_is_an_error_after_the_move() {
    let drive = bucket_drive("partmeta").await;
    drive.api().write_all(&ctx(), BUCKET.into(), "src".into(), b"data".to_vec()).await.unwrap();
    // `dst.meta` is a directory: the metadata of the part cannot be written
    std::fs::create_dir_all(drive.path("bucket-a/dst.meta")).unwrap();
    let error = drive.api().rename_part(&ctx(), mv(BUCKET, "src", BUCKET, "dst"), b"meta".to_vec(), String::new()).await.unwrap_err();
    assert!(!error.to_string().is_empty());
    assert!(drive.path("bucket-a/dst").is_file(), "the part itself was moved");
}

// ---- volumes, listings ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bulk_make_stops_at_the_first_error_that_is_no_existing_volume() {
    let drive = bucket_drive("bulkstop").await;
    let error = drive
        .api()
        .make_vol_bulk(&ctx(), vec![BUCKET.into(), "ab".into(), "bucket-never".into()])
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &s3lite_types::domain::types::RequestError::InvalidArgument), "{error:#}");
    assert!(!drive.path("bucket-never").exists(), "nothing after the failure was made");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_volume_list_leaves_out_files_and_names_that_are_too_short() {
    let drive = bucket_drive("listvols").await;
    std::fs::write(drive.path("stray-file"), b"x").unwrap();
    std::fs::create_dir_all(drive.path("ab")).unwrap();
    let names: Vec<String> = drive.api().list_vols(&ctx()).await.unwrap().into_iter().map(|vol| vol.name).collect();
    assert!(names.contains(&BUCKET.to_string()));
    assert!(!names.contains(&"stray-file".to_string()) && !names.contains(&"ab".to_string()), "{names:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn listing_a_directory_checks_the_original_volume_and_tells_a_missing_volume() {
    let drive = bucket_drive("listdir").await;
    drive.api().write_all(&ctx(), BUCKET.into(), "dir/a".into(), b"x".to_vec()).await.unwrap();
    drive.api().write_all(&ctx(), BUCKET.into(), "dir/b".into(), b"x".to_vec()).await.unwrap();
    let list = |origvolume: &'static str, volume: &'static str, path: &'static str, count: isize| {
        let storage = drive.disk.clone();
        async move { storage.list_dir(&ctx(), origvolume.into(), StoragePath::new(volume, path), count).await }
    };
    assert_eq!(list(BUCKET, BUCKET, "dir", -1).await.unwrap().len(), 2);
    assert_eq!(list("", BUCKET, "dir", 1).await.unwrap().len(), 1, "a count limits the listing");
    assert!(is_storage_err(&list("ghost-volume", BUCKET, "dir", -1).await.unwrap_err(), &SE::VolumeNotFound));
    assert!(is_storage_err(&list("", "ghost-volume", "dir", -1).await.unwrap_err(), &SE::VolumeNotFound));
    assert!(is_storage_err(&list("", BUCKET, "nothing", -1).await.unwrap_err(), &SE::FileNotFound));
    let error = drive.xl.list_dir(&cancelled(), "", &StoragePath::new(BUCKET, "dir"), -1).await.unwrap_err();
    assert!(error.to_string().contains("cancel"), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_metadata_replace_removes_its_temporary_file() {
    let host = TestEnv::new();
    let drive = open_drive_on(&host, "meta-replace");
    drive.api().make_vol(&ctx(), BUCKET.into()).await.unwrap();
    let mut file_info = object_version("obj", "", 1_700_000_000);
    put_version(&drive, "obj", file_info.clone()).await;
    let meta = drive.path("bucket-a/obj/xl.meta");
    let saved = meta.with_extension("saved");
    let tmp = drive.path(".s3lite.sys/tmp");
    let (sender, _receiver) = tokio::sync::mpsc::channel(1);
    let done = tokio_util::sync::CancellationToken::new().drop_guard();
    let fail_replace = Arc::new({
        let (meta, saved, tmp) = (meta.clone(), saved.clone(), tmp.clone());
        move |event: &admin_types::TraceInfo| {
            if event.func_name == "os.OpenFileW" && std::path::Path::new(&event.path).starts_with(&tmp) {
                std::fs::rename(&meta, &saved).unwrap();
                std::fs::create_dir(&meta).unwrap();
            }
            false
        }
    });
    host.bus.subscribe(admin_types::TRACE_OS, sender, done.token().clone(), Some(fail_replace)).unwrap();
    file_info.metadata.insert("x-amz-meta-tag".into(), "replacement".into());
    let error = drive.api().update_metadata(&ctx(), StoragePath::new(BUCKET, "obj"), file_info, Default::default())
        .await.unwrap_err();
    let rename = error.downcast_ref::<s3lite_types::reloc::misc::RenameError>().unwrap_or_else(|| panic!("{error:#}"));
    assert_eq!(rename.source.kind(), std::io::ErrorKind::IsADirectory);
    let failed_temp = std::path::Path::new(&rename.from);
    assert!(failed_temp.starts_with(tmp) && !failed_temp.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_a_volume_that_is_not_there_or_a_force_delete_of_one_with_content() {
    let drive = bucket_drive("delvol").await;
    let error = drive.api().delete_vol(&ctx(), "ghost-volume".into(), false).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::VolumeNotFound), "{error:#}");
    let error = drive.api().delete_vol(&ctx(), "ghost-volume".into(), true).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::VolumeNotFound), "{error:#}");
    drive.api().write_all(&ctx(), BUCKET.into(), "dir/a".into(), b"x".to_vec()).await.unwrap();
    drive.api().delete_vol(&ctx(), BUCKET.into(), true).await.unwrap();
    assert!(!drive.path("bucket-a").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reading_the_metadata_of_an_item_gives_its_xl_meta_without_the_inline_data() {
    let drive = bucket_drive("readmeta").await;
    put_version(&drive, "obj", object_version("obj", "", 1_700_000_000)).await;
    let path = drive.path("bucket-a/obj/xl.meta").to_str().unwrap().to_string();
    let bytes = drive.xl.read_metadata(&ctx(), &path).await.unwrap();
    assert_eq!(bytes, std::fs::read(&path).unwrap());
    let error = drive.xl.read_metadata(&ctx(), &drive.path("bucket-a/obj").to_str().unwrap().to_string()).await.unwrap_err();
    assert!(format!("{error:#}").to_lowercase().contains("is a directory"), "a directory has no metadata: {error:#}");
    let error = drive.xl.read_metadata(&cancelled(), &path).await.unwrap_err();
    assert!(error.to_string().contains("cancel"), "{error:#}");
    let long = format!("/{}", "n".repeat(300));
    assert!(is_storage_err(&drive.xl.read_metadata(&ctx(), &long).await.unwrap_err(), &SE::FileNameTooLong));
}
