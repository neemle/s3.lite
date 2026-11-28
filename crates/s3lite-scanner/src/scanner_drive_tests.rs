use crate::cmd::XlStorage;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::{cachevalue, sysdirs::SysDirs};
use s3lite_types::cmd::{DiskInfo, FileInfo, XlMetaV2, new_file_info};
use s3lite_time::Timestamp;
use s3lite_xl_storage::host::{DefaultXlStorageHost, XlStorageHost};
use tokio::sync::mpsc;

pub(crate) struct TempDrive(PathBuf);

impl TempDrive {
    pub(crate) fn new() -> Self {
        let path = std::env::temp_dir().join(format!("s3lite-scanner-unit-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    pub(crate) fn write(&self, relative: &str, data: &[u8]) -> String {
        let path = self.0.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, data).unwrap();
        path.to_str().unwrap().to_owned()
    }

    #[cfg(unix)]
    pub(crate) fn cyclic_link(&self, relative: &str) {
        std::os::unix::fs::symlink(relative, self.0.join(relative)).unwrap();
    }

    pub(crate) fn drive(&self, info: impl Fn() -> DiskInfo + Send + Sync + 'static) -> Arc<XlStorage> {
        self.drive_with_host(info, Arc::new(DefaultXlStorageHost::new()))
    }

    pub(crate) fn drive_with_host(
        &self, info: impl Fn() -> DiskInfo + Send + Sync + 'static, host: Arc<dyn XlStorageHost>,
    ) -> Arc<XlStorage> {
        let cache = cachevalue::new::<DiskInfo>();
        cache.init_once(Duration::ZERO, Default::default(), Arc::new(move || Ok(info())));
        let (purge_tx, purge_rx) = mpsc::channel(1);
        Arc::new(XlStorage {
            scanning: 0.into(),
            drive_path: self.0.to_str().unwrap().to_owned(),
            endpoint: Default::default(),
            host,
            sys: SysDirs::standard(),
            global_sync: false,
            o_direct: false,
            format_file: String::new(),
            disk_info_cache: cache,
            rw_mutex: Default::default(),
            nr_requests: 0,
            major: 0,
            minor: 0,
            fs_type: String::new(),
            immediate_purge: purge_tx,
            immediate_purge_rx: Some(purge_rx).into(),
            immediate_purge_cancel: Ctx::background().child(),
            rotational: false,
            walk_mu: None,
            walk_read_mu: None,
        })
    }
}

pub(crate) fn disk_version(object: &str, size: i64, modified: Timestamp) -> FileInfo {
    FileInfo {
        version_id: uuid::Uuid::new_v4().to_string(),
        size,
        mod_time: modified,
        ..new_file_info(object, 2, 2)
    }
}

pub(crate) fn metadata(versions: Vec<FileInfo>) -> Vec<u8> {
    let mut xl = XlMetaV2::default();
    for version in versions {
        xl.add_version(version).unwrap();
    }
    xl.append_to(Vec::new()).unwrap()
}

impl Drop for TempDrive {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
