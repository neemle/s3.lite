//! Part checks, part metadata, stat of files (with patterns), renames of files and parts, and the listing edges.
use s3lite_admin_types as admin_types;
use crate::common::*;
use s3lite_ports::ports::storage::{RenameMove, StoragePath};
use s3lite_types::cmd::{
    CHECK_PART_FILE_NOT_FOUND, CHECK_PART_SUCCESS, CHECK_PART_UNKNOWN, CHECK_PART_VOLUME_NOT_FOUND, ObjectPartInfo,
    StorageError as SE,
};
use s3lite_types::domain::types::PeerError;
use std::sync::Arc;

fn cancelled() -> s3lite_ctx::Ctx {
    let context = s3lite_ctx::Ctx::background().child();
    context.cancel();
    context
}

fn mv(src_volume: &str, src: &str, dst_volume: &str, dst: &str) -> RenameMove {
    RenameMove { src: StoragePath::new(src_volume, src), dst: StoragePath::new(dst_volume, dst) }
}

// ---- CheckParts and VerifyFile on things that are no part files ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn check_parts_tells_a_directory_a_file_below_a_file_and_a_path_too_long_for_the_os() {
    let drive = bucket_drive("checkodd").await;
    let file_info = object_version("obj", "", 1_700_000_000);
    let part_dir = drive.path(&format!("bucket-a/obj/{}/part.1", file_info.data_dir));
    std::fs::create_dir_all(&part_dir).unwrap();
    let results = drive.api().check_parts(&ctx(), BUCKET.into(), "obj".into(), file_info.clone()).await.unwrap().results;
    assert_eq!(results, vec![CHECK_PART_FILE_NOT_FOUND], "a directory is no part file");

    std::fs::write(drive.path("bucket-a/plain"), b"x").unwrap();
    let results = drive.api().check_parts(&ctx(), BUCKET.into(), "plain".into(), file_info.clone()).await.unwrap().results;
    assert_eq!(results, vec![CHECK_PART_FILE_NOT_FOUND], "below a file there is nothing");

    // Every name is short enough, the whole path is more than the OS takes: the check cannot tell what is wrong.
    let deep = vec!["n".repeat(100); 50].join("/");
    let results = drive.api().check_parts(&ctx(), BUCKET.into(), deep, file_info.clone()).await.unwrap().results;
    assert_eq!(results, vec![CHECK_PART_UNKNOWN]);

    let results = drive.api().check_parts(&ctx(), "ghost-volume".into(), "obj".into(), file_info.clone()).await.unwrap().results;
    assert_eq!(results, vec![CHECK_PART_VOLUME_NOT_FOUND]);
    let results = drive.api().check_parts(&ctx(), ".s3lite.sys/tmp".into(), "ghost".into(), file_info).await.unwrap().results;
    assert_eq!(results, vec![CHECK_PART_FILE_NOT_FOUND], "the system volumes are not checked for existence");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn verifying_a_part_that_cannot_be_read_is_an_unknown_result_not_a_success() {
    let drive = bucket_drive("verifyodd").await;
    let file_info = object_version("obj", "", 1_700_000_000);
    std::fs::create_dir_all(drive.path(&format!("bucket-a/obj/{}/part.1", file_info.data_dir))).unwrap();
    let results = drive.api().verify_file(&ctx(), BUCKET.into(), "obj".into(), file_info.clone()).await.unwrap().results;
    assert_eq!(results.len(), 1);
    assert_ne!(results[0], CHECK_PART_SUCCESS);

    let error = drive.api().verify_file(&ctx(), "ghost-volume".into(), "obj".into(), file_info).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::VolumeNotFound), "{error:#}");
}

// ---- part metadata ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn part_metadata_is_read_with_the_failure_of_each_part_reported_in_its_entry() {
    let drive = bucket_drive("readparts").await;
    let info = ObjectPartInfo { number: 1, size: 10, actual_size: 10, e_tag: "tag".into(), ..Default::default() };
    drive.api().write_all(&ctx(), BUCKET.into(), "up/part.1".into(), vec![1u8; 10]).await.unwrap();
    drive.api().write_all(&ctx(), BUCKET.into(), "up/part.1.meta".into(), info.marshal_msg(Vec::new()).unwrap()).await.unwrap();
    // part 2 has a metadata file but no part file, part 3 has garbage, part 4 has nothing
    drive.api().write_all(&ctx(), BUCKET.into(), "up/part.2.meta".into(), info.marshal_msg(Vec::new()).unwrap()).await.unwrap();
    drive.api().write_all(&ctx(), BUCKET.into(), "up/part.3".into(), vec![1u8; 10]).await.unwrap();
    drive.api().write_all(&ctx(), BUCKET.into(), "up/part.3.meta".into(), b"garbage".to_vec()).await.unwrap();
    drive.api().write_all(&ctx(), BUCKET.into(), "up/part.4".into(), vec![1u8; 10]).await.unwrap();

    let paths: Vec<String> = ["up/part.1.meta", "up/part.2.meta", "up/part.3.meta", "up/part.4.meta", "up/other"].map(String::from).to_vec();
    let parts = drive.api().read_parts(&ctx(), BUCKET.into(), paths.clone()).await.unwrap();
    let parts: Vec<_> = parts.into_iter().map(|part| part.unwrap()).collect();
    assert_eq!((parts[0].number, parts[0].size, parts[0].error.as_str()), (1, 10, ""));
    assert!(!parts[1].error.is_empty(), "no part file: {:?}", parts[1]);
    assert!(!parts[2].error.is_empty(), "garbage metadata: {:?}", parts[2]);
    assert_eq!(parts[2].number, 3, "the number is read from the name");
    assert!(!parts[3].error.is_empty(), "no metadata file: {:?}", parts[3]);
    assert_eq!(parts[4].number, 0, "a name that is no part name has no number");

    let parts = drive.xl.read_parts(&cancelled(), BUCKET, paths).await.unwrap();
    assert!(parts.iter().all(|part| part.as_ref().unwrap().error.contains("cancel")), "a canceled call reads nothing");
}

// ---- StatInfoFile ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stat_of_a_file_names_it_relative_to_the_volume() {
    let drive = bucket_drive("stat").await;
    drive.api().write_all(&ctx(), BUCKET.into(), "dir/file".into(), vec![1u8; 7]).await.unwrap();
    let stat = drive.api().stat_info_file(&ctx(), BUCKET.into(), "dir/file".into(), false).await.unwrap();
    assert_eq!((stat[0].name.as_str(), stat[0].size, stat[0].dir), ("dir/file", 7, false));
    let stat = drive.api().stat_info_file(&ctx(), BUCKET.into(), "dir".into(), false).await.unwrap();
    assert!(stat[0].dir);

    let error = drive.api().stat_info_file(&ctx(), BUCKET.into(), "dir/none".into(), false).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::PathNotFound), "{error:#}");
    let error = drive.api().stat_info_file(&ctx(), "ghost-volume".into(), "x".into(), false).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::VolumeNotFound), "{error:#}");
    let error = drive.api().stat_info_file(&ctx(), BUCKET.into(), "n".repeat(300), false).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNameTooLong), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stat_with_a_pattern_lists_the_matches_and_with_a_double_star_the_trees_below() {
    let drive = bucket_drive("statglob").await;
    for path in ["g/a.txt", "g/b.txt", "g/sub/c.txt", "g/sub/deeper/d.txt", "other/e.txt"] {
        drive.api().write_all(&ctx(), BUCKET.into(), path.into(), b"x".to_vec()).await.unwrap();
    }
    let names = |stat: Vec<s3lite_types::cmd::StatInfo>| stat.into_iter().map(|info| info.name).collect::<Vec<_>>();

    let flat = drive.api().stat_info_file(&ctx(), BUCKET.into(), "g/*.txt".into(), true).await.unwrap();
    assert_eq!(names(flat), ["g/a.txt", "g/b.txt"]);
    let tree = drive.api().stat_info_file(&ctx(), BUCKET.into(), "g/**".into(), true).await.unwrap();
    assert_eq!(
        names(tree),
        ["g/", "g/a.txt", "g/b.txt", "g/sub", "g/sub/c.txt", "g/sub/deeper", "g/sub/deeper/d.txt"].map(|name| name.trim_end_matches('/').to_string()),
    );
    let some = drive.api().stat_info_file(&ctx(), BUCKET.into(), "**/*.txt".into(), true).await.unwrap();
    assert!(names(some).contains(&"g/sub/deeper/d.txt".to_string()));
    let none = drive.api().stat_info_file(&ctx(), BUCKET.into(), "g/*.none".into(), true).await.unwrap();
    assert!(none.is_empty(), "a pattern without a match lists nothing");
    let error = drive.api().stat_info_file(&ctx(), BUCKET.into(), "g/[".into(), true).await.unwrap_err();
    assert!(error.to_string().contains("syntax error in pattern"), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_double_star_does_not_follow_symbolic_links() {
    let drive = bucket_drive("statlink").await;
    drive.api().write_all(&ctx(), BUCKET.into(), "real/file".into(), b"x".to_vec()).await.unwrap();
    std::os::unix::fs::symlink(drive.path("bucket-a/real"), drive.path("bucket-a/link")).unwrap();
    let stat = drive.api().stat_info_file(&ctx(), BUCKET.into(), "**".into(), true).await.unwrap();
    let names: Vec<_> = stat.into_iter().map(|info| info.name).collect();
    assert!(names.contains(&"link".to_string()));
    assert!(!names.contains(&"link/file".to_string()), "the link is listed, not walked: {names:?}");
}

// ---- renames of files and parts ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn renaming_files_and_directories_keeps_files_with_files_and_directories_with_directories() {
    let drive = bucket_drive("renamefile").await;
    for path in ["a/f1", "full/inside", "gone-dir/f2"] {
        drive.api().write_all(&ctx(), BUCKET.into(), path.into(), b"x".to_vec()).await.unwrap();
    }
    std::fs::create_dir_all(drive.path("bucket-a/empty-target")).unwrap();
    std::fs::write(drive.path("bucket-a/plain"), b"x").unwrap();

    drive.api().rename_file(&ctx(), mv(BUCKET, "a/f1", BUCKET, "moved/f1")).await.unwrap();
    assert!(drive.path("bucket-a/moved/f1").is_file());
    assert!(!drive.path("bucket-a/a").exists(), "the emptied parent of the source is removed");

    // a directory takes the place of an empty directory
    drive.api().rename_file(&ctx(), mv(BUCKET, "gone-dir/", BUCKET, "empty-target/")).await.unwrap();
    assert!(drive.path("bucket-a/empty-target/f2").is_file());

    for (src, dst) in [("moved/f1", "empty-target/"), ("full/", "plain/"), ("full/", "empty-target/"), ("full/", "ghost-dir/")] {
        let result = drive.api().rename_file(&ctx(), mv(BUCKET, src, BUCKET, dst)).await;
        if dst == "ghost-dir/" {
            result.unwrap();
        } else {
            let error = result.unwrap_err();
            assert!(is_storage_err(&error, &SE::FileAccessDenied), "{src} -> {dst}: {error:#}");
        }
    }
    std::fs::write(drive.path("bucket-a/target-file"), b"x").unwrap();
    std::fs::create_dir_all(drive.path("bucket-a/src-dir")).unwrap();
    let error = drive.api().rename_file(&ctx(), mv(BUCKET, "src-dir/", BUCKET, "target-file/")).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileAccessDenied), "a directory cannot replace a file: {error:#}");
}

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
