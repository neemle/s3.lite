//! Versions: xl.meta written, read, updated and deleted through the StorageAPI, with the on-disk layout asserted.
use crate::common::*;
use s3lite_time::Timestamp;
use s3lite_ports::ports::storage::{DeleteVersionOpts, FileSource, RenameMove, StoragePath, VersionLoc};
use s3lite_types::cmd::{new_file_info, FileInfo, ObjectPartInfo, RenameOptions, StorageError as SE, UpdateMetadataOpts};
use s3lite_types::reloc::xl_consts::ReadOptions;
use uuid::Uuid;

const BUCKET: &str = "bucket-a";

async fn drive(tag: &str) -> Drive {
    let d = open_drive(tag);
    d.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    d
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

async fn write(d: &Drive, object: &str, file_info: FileInfo) {
    d.api()
        .write_metadata(&ctx(), String::new(), StoragePath::new(BUCKET, object), file_info)
        .await
        .unwrap();
}

async fn read(d: &Drive, object: &str, version_id: &str) -> anyhow::Result<FileInfo> {
    let loc = VersionLoc {
        origvolume: String::new(),
        path: StoragePath::new(BUCKET, object),
        version_id: version_id.to_string(),
    };
    d.api().read_version(&ctx(), loc, ReadOptions::default()).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn write_metadata_produces_an_xl2_file_that_reads_back() {
    let d = drive("meta").await;
    let v1 = Uuid::new_v4().to_string();
    let file_info = version("photos/cat.jpg", &v1, 1_700_000_000);
    let want_dd = file_info.data_dir.clone();
    write(&d, "photos/cat.jpg", file_info).await;

    let raw = std::fs::read(d.path("bucket-a/photos/cat.jpg/xl.meta")).unwrap();
    assert_eq!(&raw[..4], b"XL2 ", "xl.meta starts with the v2 magic");

    let got = read(&d, "photos/cat.jpg", "").await.unwrap();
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
    let d = drive("readxl").await;
    write(&d, "obj", version("obj", &Uuid::new_v4().to_string(), 1_700_000_000)).await;
    let raw = d
        .api()
        .read_xl(&ctx(), BUCKET.into(), "obj".into(), false)
        .await
        .unwrap();
    assert_eq!(raw.buf.unwrap(), std::fs::read(d.path("bucket-a/obj/xl.meta")).unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn several_versions_are_ordered_newest_first_and_individually_readable() {
    let d = drive("multiver").await;
    let (a, b, c) = (
        Uuid::new_v4().to_string(),
        Uuid::new_v4().to_string(),
        Uuid::new_v4().to_string(),
    );
    write(&d, "obj", version("obj", &a, 1_700_000_100)).await;
    write(&d, "obj", version("obj", &c, 1_700_000_300)).await;
    write(&d, "obj", version("obj", &b, 1_700_000_200)).await;

    let latest = read(&d, "obj", "").await.unwrap();
    assert_eq!(
        latest.version_id, c,
        "the newest ModTime is the latest version regardless of write order"
    );
    assert_eq!(latest.num_versions, 3);
    for (id, secs) in [(&a, 1_700_000_100), (&b, 1_700_000_200), (&c, 1_700_000_300)] {
        let file_info = read(&d, "obj", id).await.unwrap();
        assert_eq!(
            (file_info.version_id.as_str(), file_info.mod_time.unix_nanos() / 1_000_000_000),
            (id.as_str(), secs)
        );
    }
    let error = read(&d, "obj", &Uuid::new_v4().to_string()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileVersionNotFound), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_delete_marker_is_a_version_of_its_own() {
    let d = drive("marker").await;
    let (a, m) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    write(&d, "obj", version("obj", &a, 1_700_000_100)).await;
    let mut marker = FileInfo::default();
    marker.volume = BUCKET.into();
    marker.name = "obj".into();
    marker.version_id = m.clone();
    marker.deleted = true;
    marker.mod_time = Timestamp::from_secs_nanos(1_700_000_200, 0);
    write(&d, "obj", marker).await;

    let latest = read(&d, "obj", "").await.unwrap();
    assert!(latest.deleted, "the delete marker hides the object");
    assert_eq!(latest.version_id, m);
    assert!(
        !read(&d, "obj", &a).await.unwrap().deleted,
        "the older version is still readable by id"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_versions_rewrites_xl_meta_and_the_last_one_removes_the_object() {
    let d = drive("delver").await;
    let (a, b) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    let fa = version("obj", &a, 1_700_000_100);
    let fb = version("obj", &b, 1_700_000_200);
    write(&d, "obj", fa.clone()).await;
    write(&d, "obj", fb.clone()).await;
    let before = std::fs::metadata(d.path("bucket-a/obj/xl.meta")).unwrap().len();

    d.api()
        .delete_version(&ctx(), StoragePath::new(BUCKET, "obj"), fb, del_opts())
        .await
        .unwrap();
    let latest = read(&d, "obj", "").await.unwrap();
    assert_eq!(
        latest.version_id, a,
        "after the newest is deleted the older one is the latest"
    );
    assert!(
        std::fs::metadata(d.path("bucket-a/obj/xl.meta")).unwrap().len() < before,
        "xl.meta lost an entry"
    );

    d.api()
        .delete_version(&ctx(), StoragePath::new(BUCKET, "obj"), fa, del_opts())
        .await
        .unwrap();
    assert!(
        !d.path("bucket-a/obj").exists(),
        "the last version takes the object directory with it"
    );
    let error = read(&d, "obj", "").await.unwrap_err();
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
    let d = drive("updmeta").await;
    let a = Uuid::new_v4().to_string();
    let mut file_info = version("obj", &a, 1_700_000_100);
    write(&d, "obj", file_info.clone()).await;
    file_info.metadata.insert("x-amz-meta-color".to_string(), "blue".to_string());
    d.api()
        .update_metadata(
            &ctx(),
            StoragePath::new(BUCKET, "obj"),
            file_info,
            UpdateMetadataOpts::default(),
        )
        .await
        .unwrap();
    let got = read(&d, "obj", &a).await.unwrap();
    assert_eq!(got.metadata.get("x-amz-meta-color").map(String::as_str), Some("blue"));
    assert_eq!(got.size, 1000, "the rest of the version is untouched");
}

async fn stage_part(d: &Drive, tmp_path: &str, data_dir: &str, bytes: &[u8]) {
    let mut rd = bytes;
    let source = FileSource {
        size: bytes.len() as i64,
        reader: &mut rd,
    };
    let p = StoragePath::new(".minio.sys/tmp", format!("{tmp_path}/{data_dir}/part.1"));
    d.api().create_file(&ctx(), String::new(), p, source).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rename_data_commits_a_staged_object_and_replaces_the_old_data_dir() {
    let d = drive("renamedata").await;
    let bytes1 = vec![1u8; 1000];
    let bytes2 = vec![2u8; 1000];

    let fi1 = version("obj", "", 1_700_000_100);
    stage_part(&d, "stage-1", &fi1.data_dir, &bytes1).await;
    let mv = RenameMove {
        src: StoragePath::new(".minio.sys/tmp", "stage-1"),
        dst: StoragePath::new(BUCKET, "obj"),
    };
    d.api()
        .rename_data(&ctx(), mv, fi1.clone(), RenameOptions::default())
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(d.path(&format!("bucket-a/obj/{}/part.1", fi1.data_dir))).unwrap(),
        bytes1
    );
    assert!(d.path("bucket-a/obj/xl.meta").is_file());
    assert!(
        !d.path(".minio.sys/tmp/stage-1").exists(),
        "the staging directory is consumed"
    );

    // Overwrite of the null version with a new data dir: the old data is replaced.
    let fi2 = version("obj", "", 1_700_000_200);
    stage_part(&d, "stage-2", &fi2.data_dir, &bytes2).await;
    let mv = RenameMove {
        src: StoragePath::new(".minio.sys/tmp", "stage-2"),
        dst: StoragePath::new(BUCKET, "obj"),
    };
    let response = d
        .api()
        .rename_data(&ctx(), mv, fi2.clone(), RenameOptions::default())
        .await
        .unwrap();
    assert_eq!(
        response.old_data_dir, fi1.data_dir,
        "the response names the data dir that was replaced"
    );
    assert_eq!(
        std::fs::read(d.path(&format!("bucket-a/obj/{}/part.1", fi2.data_dir))).unwrap(),
        bytes2
    );
    assert_eq!(read(&d, "obj", "").await.unwrap().data_dir, fi2.data_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn write_metadata_over_a_corrupt_xl_meta_starts_a_fresh_one() {
    // Pinned (Go parity): an xl.meta that fails to load is replaced, not repaired: the versions it held are gone.
    let d = drive("corruptwrite").await;
    let a = Uuid::new_v4().to_string();
    write(&d, "obj", version("obj", &a, 1_700_000_100)).await;
    std::fs::write(d.path("bucket-a/obj/xl.meta"), b"XL2 \x01\x00garbage garbage garbage").unwrap();

    let b = Uuid::new_v4().to_string();
    write(&d, "obj", version("obj", &b, 1_700_000_200)).await;
    assert_eq!(read(&d, "obj", "").await.unwrap().num_versions, 1);
    let error = read(&d, "obj", &a).await.unwrap_err();
    assert!(
        is_storage_err(&error, &SE::FileVersionNotFound),
        "the old version is lost: {error:#}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reading_a_corrupt_xl_meta_is_an_error_not_a_panic() {
    let d = drive("corruptread").await;
    write(&d, "obj", version("obj", &Uuid::new_v4().to_string(), 1_700_000_100)).await;
    let good = std::fs::read(d.path("bucket-a/obj/xl.meta")).unwrap();
    for cut in (0..good.len()).step_by(7) {
        std::fs::write(d.path("bucket-a/obj/xl.meta"), &good[..cut]).unwrap();
        let r = s3lite_testkit::catch_panic(|| {
            tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(read(&d, "obj", "")))
        });
        let r = r.unwrap_or_else(|p| panic!("ReadVersion panicked on a {cut}-byte prefix: {p}"));
        assert!(
            r.is_err(),
            "a truncated xl.meta ({cut} of {} bytes) is not a valid version",
            good.len()
        );
    }
}
