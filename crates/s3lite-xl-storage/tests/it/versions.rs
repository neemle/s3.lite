//! Versions: xl.meta written, read, updated and deleted through the StorageAPI, with the on-disk layout asserted.
use crate::common::*;
use s3lite_time::Timestamp;
use s3lite_ports::ports::storage::{DeleteVersionOpts, FileSource, RenameMove, StoragePath, VersionLoc};
use s3lite_types::cmd::{new_file_info, FileInfo, ObjectPartInfo, RenameOptions, StorageError as SE, UpdateMetadataOpts};
use s3lite_types::reloc::xl_consts::ReadOptions;
use uuid::Uuid;

mod metadata_version_reads;
mod metadata_updates_and_corruption;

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

fn del_opts() -> DeleteVersionOpts {
    DeleteVersionOpts {
        force_del_marker: false,
        opts: Default::default(),
    }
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
