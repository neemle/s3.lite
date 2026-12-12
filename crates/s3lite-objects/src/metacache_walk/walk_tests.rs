use super::{WalkDirOptions, xl_storage_walk_dir};
use super::constants::{EXT4, XFS};
use super::walk_dir_state::legacy_fs_of;
use super::directory_listing::DirectoryListing;
use crate::cmd::{ListPathOptions, StorageAPI, StorageError, XL_STORAGE_FORMAT_FILE, XlMetaV2};
use crate::ErasureObjects;
use crate::object_version_revision_tests::object_info;
use crate::restore_generation_tests::erasure_set;
use crate::metacache_walk::WalkDirState;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::objnames::encode_dir_object;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_metacache::cmd::{MetaCacheEntry, ReadFilter, WalkDirWriter, new_metacache_reader};
use s3lite_types::cmd::new_endpoint;
use s3lite_xl_storage::cmd::{OsMetrics, XlStorage, new_xl_storage, new_xl_storage_disk_id_check};
use s3lite_xl_storage::host::{DefaultXlStorageHost, TraceBus, XlStorageHost};
use std::io::Cursor;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::AsyncReadExt;

const BUCKET: &str = "reports";

struct LocalDriveHost(DefaultXlStorageHost);

#[async_trait::async_trait]
impl XlStorageHost for LocalDriveHost {
    fn is_cicd(&self) -> bool {
        true
    }

    fn is_erasure_sd(&self) -> bool {
        true
    }

    fn trace(&self) -> TraceBus {
        self.0.trace()
    }

    fn os_metrics(&self) -> &OsMetrics {
        self.0.os_metrics()
    }

    async fn walk_dir(&self, disk: &XlStorage, ctx: &Ctx, options: WalkDirOptions, output: WalkDirWriter) -> anyhow::Result<()> {
        xl_storage_walk_dir(disk, ctx, options, output).await
    }
}

struct LocalDirectory(PathBuf);

impl Drop for LocalDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl LocalDirectory {
    fn drive() -> (Self, Arc<XlStorage>) {
        Self::drive_with_distribution("SIPMOD+PARITY")
    }

    fn drive_with_distribution(distribution: &str) -> (Self, Arc<XlStorage>) {
        let id = uuid::Uuid::new_v4();
        let path = std::env::temp_dir().join(format!("s3lite-object-walk-{id}"));
        std::fs::create_dir(&path).unwrap();
        let directory = Self(path);
        let sys = SysDirs::standard();
        let system_dir = directory.0.join(sys.meta());
        std::fs::create_dir(&system_dir).unwrap();
        let format = format!(
            r#"{{"version":"1","format":"xl","id":"unit-walk-deployment","xl":{{"version":"3","this":"{id}","sets":[["{id}"]],"distributionAlgo":"{distribution}"}}}}"#,
        );
        std::fs::write(system_dir.join("format.json"), format).unwrap();
        std::fs::create_dir(directory.0.join(BUCKET)).unwrap();

        let mut endpoint = new_endpoint(directory.0.to_str().unwrap()).unwrap();
        endpoint.pool_idx = 0;
        endpoint.set_idx = 0;
        endpoint.disk_idx = 0;
        let host = Arc::new(LocalDriveHost(DefaultXlStorageHost::new()));
        let drive = new_xl_storage(endpoint, false, host, sys).unwrap();
        (directory, drive)
    }

    fn write_object(&self, key: &str) {
        let object_dir = self.0.join(BUCKET).join(encode_dir_object(key));
        std::fs::create_dir_all(&object_dir).unwrap();
        let mut info = object_info();
        info.name = key.to_string();
        let mut metadata = XlMetaV2::default();
        metadata.add_version(info).unwrap();
        std::fs::write(object_dir.join(XL_STORAGE_FORMAT_FILE), metadata.append_to(Vec::new()).unwrap()).unwrap();
    }

    fn online_drive() -> (Self, Arc<dyn StorageAPI>) {
        let (directory, disk) = Self::drive();
        let disk_id = disk.get_disk_id().unwrap();
        let disk = new_xl_storage_disk_id_check(disk, false);
        disk.set_disk_id(&disk_id);
        (directory, disk)
    }
}

async fn listing(drive: &XlStorage, options: WalkDirOptions) -> Vec<MetaCacheEntry> {
    let (mut read, write) = tokio::io::duplex(16 << 10);
    let ctx = Ctx::background();
    let (walked, buffer) = tokio::join!(xl_storage_walk_dir(drive, &ctx, options, Box::new(write)), async {
        let mut buffer = Vec::new();
        read.read_to_end(&mut buffer).await.unwrap();
        buffer
    });
    walked.unwrap();
    let filter = ReadFilter { incl_deleted: true, incl_dirs: true, incl_versions: true, prefix: "" };
    let (entries, end) = new_metacache_reader(Box::new(Cursor::new(buffer))).read_n(-1, filter);
    assert!(s3lite_errkit::is_stream_end(&end.unwrap()));
    entries.entries.0
}

fn heal_drive_set() -> (crate::ErasureObjects, Vec<LocalDirectory>) {
    let mut directories = Vec::new();
    let mut disks = Vec::new();
    let mut endpoints = Vec::new();
    for _ in 0..4 {
        let (directory, disk) = LocalDirectory::online_drive();
        std::fs::create_dir_all(directory.0.join(SysDirs::standard().tmp())).unwrap();
        endpoints.push(disk.endpoint());
        directories.push(directory);
        disks.push(Some(disk));
    }
    let mut set = erasure_set(disks);
    set.get_endpoints = Arc::new(move || endpoints.clone());
    (set, directories)
}

async fn write_streamed_report(
    set: &crate::ErasureObjects,
    size: usize,
) -> (crate::ObjectOptions, crate::FileInfo, Vec<u8>) {
    use crate::{ObjectOptions, internal::hash};
    use s3lite_ports::ports::object::ObjectRef;
    use s3lite_types::reloc::readers::new_put_obj_reader;

    let ctx = Ctx::background();
    let object = ObjectRef::new(BUCKET, "report.csv");
    let data: Vec<_> = (0..size).map(|offset| (offset % 251) as u8).collect();
    let source = hash::new_reader(
        &ctx,
        Box::new(hash::PlainReader(Box::new(Cursor::new(data.clone())))),
        hash::Options {
            size: data.len() as i64,
            actual_size: data.len() as i64,
            ..Default::default()
        },
    )
    .unwrap();
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let stored = set
        .put_object(
            object.bucket,
            object.object,
            &mut new_put_obj_reader(Arc::new(source)),
            options.clone(),
        )
        .await
        .unwrap();
    let version = ObjectOptions {
        version_id: stored.version_id,
        ..options
    };
    let (file, _, _) = set
        .get_object_file_info(object.bucket, object.object, &version, false)
        .await
        .unwrap();
    assert!(!file.inline_data());
    (version, file, data)
}

// The state of a walk over a drive, without running the walk itself.
fn walk_state<'a>(drive: &'a XlStorage, ctx: &'a Ctx, options: &'a WalkDirOptions) -> (WalkDirState<'a>, tokio::sync::mpsc::Sender<MetaCacheEntry>) {
    let (out, _kept) = tokio::sync::mpsc::channel(1);
    let volume_dir = drive.get_vol_dir(&options.bucket).unwrap();
    (WalkDirState::new(drive, ctx, options, out.clone(), volume_dir), out)
}

mod heal_local_tests;
mod walk_drive_tests;
mod walk_folder_tests;
mod last_queued_tests;
mod walk_leftover_tests;
mod walk_depth_tests;
