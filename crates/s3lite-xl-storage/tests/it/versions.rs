//! Versions: xl.meta written, read, updated and deleted through the StorageAPI, with the on-disk layout asserted.
use crate::common::*;
use s3lite_time::Timestamp;
use s3lite_ports::ports::storage::{DeleteVersionOpts, FileSource, RenameMove, StoragePath, VersionLoc};
use s3lite_types::cmd::{new_file_info, FileInfo, ObjectPartInfo, RenameOptions, StorageError as SE, UpdateMetadataOpts};
use s3lite_types::reloc::xl_consts::ReadOptions;
use uuid::Uuid;

const BUCKET: &str = "bucket-a";

async fn drive(tag: &str) -> Drive {
    let test_drive = open_drive(tag);
    test_drive.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    test_drive
}

/// A version of `object` with one 1000-byte part (not inline), written at `secs` seconds after the epoch.
fn version(object: &str, version_id: &str, secs: i64) -> FileInfo {
    let mut file_info = new_file_info(object, 2, 2);
    file_info.volume = BUCKET.to_string();
    file_info.name = object.to_string();
    file_info.version_id = version_id.to_string();
    file_info.data_dir = Uuid::new_v4().to_string();
    file_info.size = 1000;
    file_info.mod_time = Timestamp::from_secs_nanos(secs, 0);
    file_info.erasure.index = 1;
    file_info.parts = vec![ObjectPartInfo {
        number: 1,
        size: 1000,
        actual_size: 1000,
        e_tag: "etag".into(),
        ..Default::default()
    }];
    file_info.metadata.insert("etag".to_string(), "0123456789abcdef".to_string());
    file_info
}

async fn write(drive: &Drive, object: &str, file_info: FileInfo) {
    drive.api()
        .write_metadata(&ctx(), String::new(), StoragePath::new(BUCKET, object), file_info)
        .await
        .unwrap();
}

async fn read(drive: &Drive, object: &str, version_id: &str) -> anyhow::Result<FileInfo> {
    let loc = VersionLoc {
        origvolume: String::new(),
        path: StoragePath::new(BUCKET, object),
        version_id: version_id.to_string(),
    };
    drive.api().read_version(&ctx(), loc, ReadOptions::default()).await
}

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

fn del_opts() -> DeleteVersionOpts {
    DeleteVersionOpts {
        force_del_marker: false,
        opts: Default::default(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn update_metadata_changes_user_metadata_of_one_version() {
    let test_drive = drive("updmeta").await;
    let test_new_v4 = Uuid::new_v4().to_string();
    let mut file_info = version("obj", &test_new_v4, 1_700_000_100);
    write(&test_drive, "obj", file_info.clone()).await;
    file_info.metadata.insert("x-amz-meta-color".to_string(), "blue".to_string());
    test_drive.api()
        .update_metadata(
            &ctx(),
            StoragePath::new(BUCKET, "obj"),
            file_info,
            UpdateMetadataOpts::default(),
        )
        .await
        .unwrap();
    let got = read(&test_drive, "obj", &test_new_v4).await.unwrap();
    assert_eq!(got.metadata.get("x-amz-meta-color").map(String::as_str), Some("blue"));
    assert_eq!(got.size, 1000, "the rest of the version is untouched");
}

async fn stage_part(drive: &Drive, tmp_path: &str, data_dir: &str, bytes: &[u8]) {
    let mut rd = bytes;
    let source = FileSource {
        size: bytes.len() as i64,
        reader: &mut rd,
    };
    let storage_path = StoragePath::new(".s3lite.sys/tmp", format!("{tmp_path}/{data_dir}/part.1"));
    drive.api().create_file(&ctx(), String::new(), storage_path, source).await.unwrap();
}

fn staged_move(stage: &str) -> RenameMove {
    RenameMove {
        src: StoragePath::new(".s3lite.sys/tmp", stage),
        dst: StoragePath::new(BUCKET, "obj"),
    }
}

fn assert_part_on_disk(drive: &Drive, file_info: &FileInfo, expected: &[u8]) {
    assert_eq!(
        std::fs::read(drive.path(&format!("bucket-a/obj/{}/part.1", file_info.data_dir))).unwrap(),
        expected
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rename_data_commits_a_staged_object_and_replaces_the_old_data_dir() {
    let test_drive = drive("renamedata").await;
    let bytes1 = vec![1u8; 1000];
    let bytes2 = vec![2u8; 1000];

    let fi1 = version("obj", "", 1_700_000_100);
    stage_part(&test_drive, "stage-1", &fi1.data_dir, &bytes1).await;
    test_drive.api()
        .rename_data(&ctx(), staged_move("stage-1"), fi1.clone(), RenameOptions::default())
        .await
        .unwrap();
    assert_part_on_disk(&test_drive, &fi1, &bytes1);
    assert!(test_drive.path("bucket-a/obj/xl.meta").is_file());
    assert!(
        !test_drive.path(".s3lite.sys/tmp/stage-1").exists(),
        "the staging directory is consumed"
    );

    // Overwrite of the null version with a new data dir: the old data is replaced.
    let fi2 = version("obj", "", 1_700_000_200);
    stage_part(&test_drive, "stage-2", &fi2.data_dir, &bytes2).await;
    let response = test_drive
        .api()
        .rename_data(&ctx(), staged_move("stage-2"), fi2.clone(), RenameOptions::default())
        .await
        .unwrap();
    assert_eq!(
        response.old_data_dir, fi1.data_dir,
        "the response names the data dir that was replaced"
    );
    assert_part_on_disk(&test_drive, &fi2, &bytes2);
    assert_eq!(read(&test_drive, "obj", "").await.unwrap().data_dir, fi2.data_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn losing_the_staged_metadata_before_commit_preserves_the_committed_version() {
    use std::sync::Arc;
    use s3lite_admin_types as admin_types;

    let host = TestEnv::new();
    let drive = open_drive_on(&host, "missing-staged-meta");
    drive.api().make_vol(&ctx(), BUCKET.into()).await.unwrap();
    let id = Uuid::new_v4().to_string();
    write(&drive, "obj", version("obj", &id, 1_700_000_100)).await;
    let committed_path = drive.path("bucket-a/obj/xl.meta");
    let committed = std::fs::read(&committed_path).unwrap();
    let staged = drive.path(".s3lite.sys/tmp/stage-lost/xl.meta");
    let (sender, _receiver) = tokio::sync::mpsc::channel(1);
    let done = tokio_util::sync::CancellationToken::new().drop_guard();
    let remove_stage = Arc::new(move |event: &admin_types::TraceInfo| {
        if event.func_name == "os.OpenFileW" && staged.to_str() == Some(event.path.as_str()) {
            std::fs::remove_file(&staged).unwrap();
        }
        false
    });
    host.bus.subscribe(admin_types::TRACE_OS, sender, done.token().clone(), Some(remove_stage)).unwrap();
    let mut replacement = version("obj", &id, 1_700_000_200);
    replacement.data_dir.clear();
    replacement.data = Some(vec![42; 1000]);
    replacement.set_inline_data();
    let error = drive.api().rename_data(&ctx(), staged_move("stage-lost"), replacement, RenameOptions::default())
        .await.unwrap_err();
    assert!(is_storage_err(&error, &SE::CommitMetaMissing), "{error:#}");
    assert_eq!(std::fs::read(committed_path).unwrap(), committed);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn write_metadata_over_a_corrupt_xl_meta_starts_a_fresh_one() {
    // Pinned (Go parity): an xl.meta that fails to load is replaced, not repaired: the versions it held are gone.
    let test_drive = drive("corruptwrite").await;
    let test_new_v4 = Uuid::new_v4().to_string();
    write(&test_drive, "obj", version("obj", &test_new_v4, 1_700_000_100)).await;
    std::fs::write(test_drive.path("bucket-a/obj/xl.meta"), b"XL2 \x01\x00garbage garbage garbage").unwrap();

    let second_version_id = Uuid::new_v4().to_string();
    write(&test_drive, "obj", version("obj", &second_version_id, 1_700_000_200)).await;
    assert_eq!(read(&test_drive, "obj", "").await.unwrap().num_versions, 1);
    let error = read(&test_drive, "obj", &test_new_v4).await.unwrap_err();
    assert!(
        is_storage_err(&error, &SE::FileVersionNotFound),
        "the old version is lost: {error:#}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reading_a_corrupt_xl_meta_is_an_error_not_a_panic() {
    let test_drive = drive("corruptread").await;
    write(&test_drive, "obj", version("obj", &Uuid::new_v4().to_string(), 1_700_000_100)).await;
    let good = std::fs::read(test_drive.path("bucket-a/obj/xl.meta")).unwrap();
    for cut in (0..good.len()).step_by(7) {
        std::fs::write(test_drive.path("bucket-a/obj/xl.meta"), &good[..cut]).unwrap();
        let panic_result = s3lite_testkit::catch_panic(|| {
            tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(read(&test_drive, "obj", "")))
        });
        let panic_result = panic_result.unwrap_or_else(|error| panic!("ReadVersion panicked on a {cut}-byte prefix: {error}"));
        assert!(
            panic_result.is_err(),
            "a truncated xl.meta ({cut} of {} bytes) is not a valid version",
            good.len()
        );
    }
}
