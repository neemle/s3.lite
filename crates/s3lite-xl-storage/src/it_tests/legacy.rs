//! Drives of the legacy layout (`CRCMOD` distribution): objects written as `xl.json` plus part files are still read,
//! replaced and deleted, and the legacy data survives an overwrite.
use crate::it_tests::common::*;
use s3lite_ports::ports::storage::{DeleteVersionOpts, StoragePath, VersionLoc};
use s3lite_types::cmd::{DeleteOptions, FileInfoVersions, RenameOptions, StorageError as SE};
use s3lite_types::reloc::xl_consts::ReadOptions;
use uuid::Uuid;

pub const XL_JSON: &str = r#"{"version":"1.0.1","format":"xl","stat":{"size":3,"modTime":"2020-05-01T10:00:00.5Z"},"erasure":{"algorithm":"klauspost/reedsolomon/vandermonde","data":2,"parity":2,"blockSize":10485760,"index":1,"distribution":[1,2,3,4],"checksum":[{"name":"part.1","algorithm":"highwayhash256S","hash":"00ff"}]},"minio":{"release":"DEVELOPMENT.GOGET"},"meta":{"etag":"abc","content-type":"text/plain"},"parts":[{"number":1,"name":"part.1","etag":"","size":3,"actualSize":3}]}"#;

async fn legacy_drive(tag: &str) -> Drive {
    let layout: &[&[&str]] = &[&["disk-a", "disk-b"]];
    let formatted = open_formatted(tag, &format_json("disk-a", layout, "CRCMOD"), 0, 0, 0).unwrap();
    formatted.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    formatted
}

fn write_legacy_object(drive: &Drive, object: &str) {
    let dir = drive.path(&format!("{BUCKET}/{object}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("xl.json"), XL_JSON).unwrap();
    std::fs::write(dir.join("part.1"), b"old").unwrap();
}

fn opts() -> DeleteVersionOpts {
    DeleteVersionOpts { force_del_marker: false, opts: Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_legacy_object_is_read_through_its_xl_json() {
    let drive = legacy_drive("legacyread").await;
    write_legacy_object(&drive, "old");
    let file_info = get_version(&drive, "old", "").await.unwrap();
    assert_eq!(file_info.size, 3);
    let raw = drive.api().read_xl(&ctx(), BUCKET.into(), "old".into(), true).await.unwrap();
    assert_eq!(raw.buf.unwrap(), XL_JSON.as_bytes());
    let error = get_version(&drive, "missing", &Uuid::new_v4().to_string()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileVersionNotFound), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn overwriting_a_legacy_object_renames_its_xl_json_and_keeps_its_data_in_the_legacy_dir() {
    let drive = legacy_drive("legacyover").await;
    write_legacy_object(&drive, "old");
    let file_info = object_version("old", &Uuid::new_v4().to_string(), 1_700_000_000);
    rename_in(&drive, "stage-1", "old", &file_info).await.unwrap();
    let dir = drive.path(&format!("{BUCKET}/old"));
    assert!(!dir.join("xl.json").exists(), "the xl.json became the xl.meta of the new layout");
    assert!(dir.join("xl.meta").is_file());
    assert!(get_version(&drive, "old", &file_info.version_id).await.is_ok());
    assert!(get_version(&drive, "old", "").await.is_ok(), "the legacy version is still there");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn part_files_without_an_xl_meta_are_moved_to_the_legacy_dir_by_an_overwrite() {
    let drive = legacy_drive("legacyparts").await;
    let dir = drive.path(&format!("{BUCKET}/orphan"));
    std::fs::create_dir_all(dir.join("subdir")).unwrap();
    std::fs::write(dir.join("part.1"), b"old").unwrap();
    std::fs::write(dir.join("part.2"), b"older").unwrap();
    let file_info = object_version("orphan", "", 1_700_000_000);
    rename_in(&drive, "stage-1", "orphan", &file_info).await.unwrap();
    assert_eq!(std::fs::read(dir.join("legacy/part.1")).unwrap(), b"old");
    assert_eq!(std::fs::read(dir.join("legacy/part.2")).unwrap(), b"older");
    assert!(dir.join("subdir").is_dir(), "directories are not legacy data");
    assert!(dir.join("xl.meta").is_file());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_in_place_of_the_legacy_directory_prevents_an_overwrite() {
    let drive = legacy_drive("legacy-dir-conflict").await;
    let directory = drive.path(&format!("{BUCKET}/obj"));
    std::fs::create_dir(&directory).unwrap();
    std::fs::write(directory.join("part.1"), b"old part").unwrap();
    std::fs::write(directory.join("legacy"), b"not a directory").unwrap();
    let version = object_version("obj", "", 1_700_000_000);
    stage_data(&drive, "stage-1", &version, &[8; 1000]).await;

    let error = drive
        .api()
        .rename_data(&ctx(), staged_move("stage-1", "obj"), version.clone(), RenameOptions::default())
        .await
        .unwrap_err();

    assert!(is_storage_err(&error, &SE::FileNotFound), "{error:#}");
    assert_eq!(std::fs::read(directory.join("part.1")).unwrap(), b"old part");
    assert!(!directory.join("xl.meta").exists());
    let staged = drive.path(&format!(".minio.sys/tmp/stage-1/{}/part.1", version.data_dir));
    assert_eq!(std::fs::read(staged).unwrap(), vec![8; 1000]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conflict_moving_a_legacy_part_prevents_the_new_version_from_being_published() {
    let drive = legacy_drive("legacy-part-conflict").await;
    let directory = drive.path(&format!("{BUCKET}/obj"));
    std::fs::create_dir_all(directory.join("legacy/part.1")).unwrap();
    std::fs::write(directory.join("part.1"), b"old part").unwrap();
    let version = object_version("obj", "", 1_700_000_000);

    let error = rename_in(&drive, "stage-1", "obj", &version).await.unwrap_err();

    assert!(is_storage_err(&error, &SE::FileNotFound), "{error:#}");
    assert_eq!(std::fs::read(directory.join("part.1")).unwrap(), b"old part");
    assert!(!directory.join("xl.meta").exists());
    assert!(!directory.join(&version.data_dir).exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_directory_without_part_files_is_not_legacy_data() {
    let drive = legacy_drive("legacynoparts").await;
    let dir = drive.path(&format!("{BUCKET}/plain"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("readme"), b"x").unwrap();
    rename_in(&drive, "stage-1", "plain", &object_version("plain", "", 1_700_000_000)).await.unwrap();
    assert!(!dir.join("legacy").exists());
    assert!(dir.join("readme").is_file());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_directory_in_place_of_legacy_metadata_blocks_an_overwrite() {
    let drive = legacy_drive("legacy-meta-directory").await;
    for (object, filename) in [("modern-name", "xl.meta"), ("legacy-name", "xl.json")] {
        let object_dir = drive.path(&format!("{BUCKET}/{object}"));
        std::fs::create_dir_all(object_dir.join(filename)).unwrap();
        std::fs::write(object_dir.join("part.1"), b"old").unwrap();
        let file_info = object_version(object, &Uuid::new_v4().to_string(), 1_700_000_000);

        let error = rename_in(&drive, object, object, &file_info).await.unwrap_err();
        assert!(is_storage_err(&error, &SE::FileNotFound), "{error:#}");
        assert_eq!(std::fs::read(object_dir.join("part.1")).unwrap(), b"old");
        assert!(object_dir.join("xl.meta").is_dir());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_corrupt_xl_json_is_dropped_by_an_overwrite() {
    let drive = legacy_drive("legacycorrupt").await;
    let dir = drive.path(&format!("{BUCKET}/broken"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("xl.json"), b"{ not json").unwrap();
    rename_in(&drive, "stage-1", "broken", &object_version("broken", "", 1_700_000_000)).await.unwrap();
    assert!(get_version(&drive, "broken", "").await.is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn legacy_json_with_an_invalid_format_does_not_create_a_version_during_overwrite() {
    let drive = legacy_drive("legacy-invalid-format").await;
    write_legacy_object(&drive, "obj");
    let directory = drive.path(&format!("{BUCKET}/obj"));
    let invalid = XL_JSON.replacen(r#""format":"xl""#, r#""format":"unknown""#, 1);
    std::fs::write(directory.join("xl.json"), invalid).unwrap();
    let version = object_version("obj", &Uuid::new_v4().to_string(), 1_700_000_000);

    rename_in(&drive, "stage-1", "obj", &version).await.unwrap();

    let stored = get_version(&drive, "obj", &version.version_id).await.unwrap();
    assert_eq!(stored.data_dir, version.data_dir);
    assert_eq!(stored.num_versions, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_corrupt_xl_meta_is_dropped_by_an_overwrite() {
    let drive = legacy_drive("legacyxl2").await;
    let first = object_version("obj", "", 1_700_000_000);
    rename_in(&drive, "stage-1", "obj", &first).await.unwrap();
    let meta = drive.path(&format!("{BUCKET}/obj/xl.meta"));
    let mut bytes = std::fs::read(&meta).unwrap();
    let keep = bytes.len() / 2;
    bytes.truncate(keep);
    std::fs::write(&meta, bytes).unwrap();
    rename_in(&drive, "stage-2", "obj", &object_version("obj", "", 1_700_000_100)).await.unwrap();
    assert_eq!(get_version(&drive, "obj", "").await.unwrap().mod_time.unix(), 1_700_000_100);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_healing_rename_purges_the_legacy_data_of_the_object() {
    let drive = legacy_drive("legacyheal").await;
    let dir = drive.path(&format!("{BUCKET}/healed"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("part.1"), b"old").unwrap();
    let mut file_info = object_version("healed", "", 1_700_000_000);
    rename_in(&drive, "stage-1", "healed", &file_info).await.unwrap();
    assert!(dir.join("legacy/part.1").is_file());

    file_info.set_healing();
    stage_data(&drive, "stage-2", &file_info, &[2u8; 1000]).await;
    drive.api().rename_data(&ctx(), staged_move("stage-2", "healed"), file_info, RenameOptions::default()).await.unwrap();
    assert!(!dir.join("legacy").exists(), "healing drops the legacy data that an earlier overwrite preserved");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_a_legacy_object_removes_its_directory() {
    let drive = legacy_drive("legacydel").await;
    write_legacy_object(&drive, "old");
    drive.api().delete_version(&ctx(), StoragePath::new(BUCKET, "old"), object_version("old", "", 1), opts()).await.unwrap();
    assert!(!drive.path(&format!("{BUCKET}/old")).exists());

    write_legacy_object(&drive, "restored");
    let mut file_info = object_version("restored", "", 1);
    file_info.expire_restored = true;
    drive.api().delete_version(&ctx(), StoragePath::new(BUCKET, "restored"), file_info, opts()).await.unwrap();
    assert!(drive.path(&format!("{BUCKET}/restored")).exists(), "a legacy object holds no completed transition: nothing to expire");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_a_legacy_version_that_is_not_there_is_a_typed_error() {
    let drive = legacy_drive("legacydelmiss").await;
    let versioned = object_version("ghost", &Uuid::new_v4().to_string(), 1);
    let error = drive.api().delete_version(&ctx(), StoragePath::new(BUCKET, "ghost"), versioned, opts()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileVersionNotFound), "{error:#}");
    let error = drive.api().delete_version(&ctx(), StoragePath::new(BUCKET, "ghost"), object_version("ghost", "", 1), opts()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNotFound), "{error:#}");

    let dir = drive.path(&format!("{BUCKET}/hollow"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("xl.json"), b"").unwrap();
    let error = drive.api().delete_version(&ctx(), StoragePath::new(BUCKET, "hollow"), object_version("hollow", "", 1), opts()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNotFound), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_versions_in_bulk_removes_legacy_objects_and_tells_the_missing_ones() {
    let drive = legacy_drive("legacybulk").await;
    write_legacy_object(&drive, "old");
    let versions = |name: &str| FileInfoVersions { volume: BUCKET.into(), name: name.into(), versions: vec![object_version(name, "", 1)], ..Default::default() };
    let errors = drive.api().delete_versions(&ctx(), BUCKET.into(), vec![versions("old"), versions("ghost")], DeleteOptions::default()).await;
    assert!(errors[0].is_none(), "{:?}", errors[0]);
    assert!(is_storage_err(errors[1].as_ref().unwrap(), &SE::FileNotFound), "{:?}", errors[1]);
    assert!(!drive.path(&format!("{BUCKET}/old")).exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_legacy_drive_reads_a_missing_object_as_missing() {
    let drive = legacy_drive("legacymissing").await;
    let loc = VersionLoc { origvolume: String::new(), path: StoragePath::new(BUCKET, "nothing"), version_id: String::new() };
    let error = drive.api().read_version(&ctx(), loc, ReadOptions::default()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNotFound), "{error:#}");
}
