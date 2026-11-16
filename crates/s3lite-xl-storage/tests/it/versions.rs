//! Versions: xl.meta written, read, updated and deleted through the StorageAPI, with the on-disk layout asserted.
use crate::common::*;
use s3lite_gostd::prelude::GoTime;
use s3lite_gostd::vendor::time::Unix;
use s3lite_ports::ports::storage::{DeleteVersionOpts, FileSource, RenameMove, StoragePath, VersionLoc};
use s3lite_types::cmd::{newFileInfo, FileInfo, ObjectPartInfo, RenameOptions, StorageError as SE, UpdateMetadataOpts};
use s3lite_types::reloc::xl_consts::ReadOptions;
use uuid::Uuid;

const BUCKET: &str = "bucket-a";

async fn drive(tag: &str) -> Drive {
    let d = open_drive(tag);
    d.api().MakeVol(&ctx(), BUCKET.to_string()).await.unwrap();
    d
}

/// A version of `object` with one 1000-byte part (not inline), written at `secs` seconds after the epoch.
fn version(object: &str, version_id: &str, secs: i64) -> FileInfo {
    let mut fi = newFileInfo(object, 2, 2);
    fi.Volume = BUCKET.to_string();
    fi.Name = object.to_string();
    fi.VersionID = version_id.to_string();
    fi.DataDir = Uuid::new_v4().to_string();
    fi.Size = 1000;
    fi.ModTime = Unix(secs, 0);
    fi.Erasure.Index = 1;
    fi.Parts = vec![ObjectPartInfo {
        Number: 1,
        Size: 1000,
        ActualSize: 1000,
        ETag: "etag".into(),
        ..Default::default()
    }];
    fi.Metadata.insert("etag".to_string(), "0123456789abcdef".to_string());
    fi
}

async fn write(d: &Drive, object: &str, fi: FileInfo) {
    d.api()
        .WriteMetadata(&ctx(), String::new(), StoragePath::new(BUCKET, object), fi)
        .await
        .unwrap();
}

async fn read(d: &Drive, object: &str, version_id: &str) -> anyhow::Result<FileInfo> {
    let loc = VersionLoc {
        origvolume: String::new(),
        path: StoragePath::new(BUCKET, object),
        versionID: version_id.to_string(),
    };
    d.api().ReadVersion(&ctx(), loc, ReadOptions::default()).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn write_metadata_produces_an_xl2_file_that_reads_back() {
    let d = drive("meta").await;
    let v1 = Uuid::new_v4().to_string();
    let fi = version("photos/cat.jpg", &v1, 1_700_000_000);
    let want_dd = fi.DataDir.clone();
    write(&d, "photos/cat.jpg", fi).await;

    let raw = std::fs::read(d.path("bucket-a/photos/cat.jpg/xl.meta")).unwrap();
    assert_eq!(&raw[..4], b"XL2 ", "xl.meta starts with the v2 magic");

    let got = read(&d, "photos/cat.jpg", "").await.unwrap();
    assert_eq!(got.VersionID, v1);
    assert_eq!(got.DataDir, want_dd);
    assert_eq!(got.Size, 1000);
    assert_eq!(got.Volume, BUCKET);
    assert_eq!(got.Name, "photos/cat.jpg");
    assert_eq!(got.ModTime.unix_nanos() / 1_000_000_000, 1_700_000_000);
    assert_eq!(got.Metadata.get("etag").map(String::as_str), Some("0123456789abcdef"));
    assert_eq!(got.Parts.len(), 1);
    assert_eq!(got.Parts[0].Size, 1000);
    assert!(got.IsLatest);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn read_xl_returns_the_bytes_on_disk() {
    let d = drive("readxl").await;
    write(&d, "obj", version("obj", &Uuid::new_v4().to_string(), 1_700_000_000)).await;
    let raw = d
        .api()
        .ReadXL(&ctx(), BUCKET.into(), "obj".into(), false)
        .await
        .unwrap();
    assert_eq!(raw.Buf.unwrap(), std::fs::read(d.path("bucket-a/obj/xl.meta")).unwrap());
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
        latest.VersionID, c,
        "the newest ModTime is the latest version regardless of write order"
    );
    assert_eq!(latest.NumVersions, 3);
    for (id, secs) in [(&a, 1_700_000_100), (&b, 1_700_000_200), (&c, 1_700_000_300)] {
        let fi = read(&d, "obj", id).await.unwrap();
        assert_eq!(
            (fi.VersionID.as_str(), fi.ModTime.unix_nanos() / 1_000_000_000),
            (id.as_str(), secs)
        );
    }
    let err = read(&d, "obj", &Uuid::new_v4().to_string()).await.unwrap_err();
    assert!(is_storage_err(&err, &SE::FileVersionNotFound), "{err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_delete_marker_is_a_version_of_its_own() {
    let d = drive("marker").await;
    let (a, m) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    write(&d, "obj", version("obj", &a, 1_700_000_100)).await;
    let mut marker = FileInfo::default();
    marker.Volume = BUCKET.into();
    marker.Name = "obj".into();
    marker.VersionID = m.clone();
    marker.Deleted = true;
    marker.ModTime = Unix(1_700_000_200, 0);
    write(&d, "obj", marker).await;

    let latest = read(&d, "obj", "").await.unwrap();
    assert!(latest.Deleted, "the delete marker hides the object");
    assert_eq!(latest.VersionID, m);
    assert!(
        !read(&d, "obj", &a).await.unwrap().Deleted,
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
        .DeleteVersion(&ctx(), StoragePath::new(BUCKET, "obj"), fb, del_opts())
        .await
        .unwrap();
    let latest = read(&d, "obj", "").await.unwrap();
    assert_eq!(
        latest.VersionID, a,
        "after the newest is deleted the older one is the latest"
    );
    assert!(
        std::fs::metadata(d.path("bucket-a/obj/xl.meta")).unwrap().len() < before,
        "xl.meta lost an entry"
    );

    d.api()
        .DeleteVersion(&ctx(), StoragePath::new(BUCKET, "obj"), fa, del_opts())
        .await
        .unwrap();
    assert!(
        !d.path("bucket-a/obj").exists(),
        "the last version takes the object directory with it"
    );
    let err = read(&d, "obj", "").await.unwrap_err();
    assert!(is_storage_err(&err, &SE::FileNotFound), "{err:#}");
}

fn del_opts() -> DeleteVersionOpts {
    DeleteVersionOpts {
        forceDelMarker: false,
        opts: Default::default(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn update_metadata_changes_user_metadata_of_one_version() {
    let d = drive("updmeta").await;
    let a = Uuid::new_v4().to_string();
    let mut fi = version("obj", &a, 1_700_000_100);
    write(&d, "obj", fi.clone()).await;
    fi.Metadata.insert("x-amz-meta-color".to_string(), "blue".to_string());
    d.api()
        .UpdateMetadata(
            &ctx(),
            StoragePath::new(BUCKET, "obj"),
            fi,
            UpdateMetadataOpts::default(),
        )
        .await
        .unwrap();
    let got = read(&d, "obj", &a).await.unwrap();
    assert_eq!(got.Metadata.get("x-amz-meta-color").map(String::as_str), Some("blue"));
    assert_eq!(got.Size, 1000, "the rest of the version is untouched");
}

async fn stage_part(d: &Drive, tmp_path: &str, data_dir: &str, bytes: &[u8]) {
    let mut rd = bytes;
    let src = FileSource {
        size: bytes.len() as i64,
        reader: &mut rd,
    };
    let p = StoragePath::new(".minio.sys/tmp", format!("{tmp_path}/{data_dir}/part.1"));
    d.api().CreateFile(&ctx(), String::new(), p, src).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rename_data_commits_a_staged_object_and_replaces_the_old_data_dir() {
    let d = drive("renamedata").await;
    let bytes1 = vec![1u8; 1000];
    let bytes2 = vec![2u8; 1000];

    let fi1 = version("obj", "", 1_700_000_100);
    stage_part(&d, "stage-1", &fi1.DataDir, &bytes1).await;
    let mv = RenameMove {
        src: StoragePath::new(".minio.sys/tmp", "stage-1"),
        dst: StoragePath::new(BUCKET, "obj"),
    };
    d.api()
        .RenameData(&ctx(), mv, fi1.clone(), RenameOptions::default())
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(d.path(&format!("bucket-a/obj/{}/part.1", fi1.DataDir))).unwrap(),
        bytes1
    );
    assert!(d.path("bucket-a/obj/xl.meta").is_file());
    assert!(
        !d.path(".minio.sys/tmp/stage-1").exists(),
        "the staging directory is consumed"
    );

    // Overwrite of the null version with a new data dir: the old data is replaced.
    let fi2 = version("obj", "", 1_700_000_200);
    stage_part(&d, "stage-2", &fi2.DataDir, &bytes2).await;
    let mv = RenameMove {
        src: StoragePath::new(".minio.sys/tmp", "stage-2"),
        dst: StoragePath::new(BUCKET, "obj"),
    };
    let resp = d
        .api()
        .RenameData(&ctx(), mv, fi2.clone(), RenameOptions::default())
        .await
        .unwrap();
    assert_eq!(
        resp.OldDataDir, fi1.DataDir,
        "the response names the data dir that was replaced"
    );
    assert_eq!(
        std::fs::read(d.path(&format!("bucket-a/obj/{}/part.1", fi2.DataDir))).unwrap(),
        bytes2
    );
    assert_eq!(read(&d, "obj", "").await.unwrap().DataDir, fi2.DataDir);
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
    assert_eq!(read(&d, "obj", "").await.unwrap().NumVersions, 1);
    let err = read(&d, "obj", &a).await.unwrap_err();
    assert!(
        is_storage_err(&err, &SE::FileVersionNotFound),
        "the old version is lost: {err:#}"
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
