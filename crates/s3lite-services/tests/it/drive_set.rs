//! One erasure set of four formatted drives on temporary directories (parity two), each drive behind a [`FaultyDrive`]
//! switchboard, under an [`ErasureObjects`] of its own: the unit the object engine works on, without the pools and the
//! service shells around it.
use crate::faulty_drive::FaultyDrive;
use crate::support::reader_of;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::cmd::*;
use s3lite_types::cmd::{Endpoint, new_endpoint};
use s3lite_xl_storage::cmd::{OsMetrics, new_xl_storage, new_xl_storage_disk_id_check};
use s3lite_xl_storage::host::{DefaultXlStorageHost, TraceBus, XlStorageHost};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const DRIVES: usize = 4;

/// The drive host of the tests: CI mode, so a temporary directory may sit on the root disk.
struct DriveHost(DefaultXlStorageHost);

impl XlStorageHost for DriveHost {
    fn is_cicd(&self) -> bool {
        true
    }
    fn trace(&self) -> TraceBus {
        self.0.trace()
    }
    fn os_metrics(&self) -> &OsMetrics {
        self.0.os_metrics()
    }
}

pub struct DriveSet {
    pub set: Arc<ErasureObjects>,
    pub drives: Vec<Arc<FaultyDrive>>,
    directories: Vec<PathBuf>,
}

impl Drop for DriveSet {
    fn drop(&mut self) {
        for directory in &self.directories {
            let _ = std::fs::remove_dir_all(directory);
        }
    }
}

fn endpoint_of(directory: &Path, drive: usize) -> Endpoint {
    let mut endpoint = new_endpoint(directory.to_str().unwrap()).expect("local endpoint");
    endpoint.pool_idx = 0;
    endpoint.set_idx = 0;
    endpoint.disk_idx = drive as i64;
    endpoint
}

impl DriveSet {
    /// The set with the buckets `bkt` and `other` made on every drive.
    pub async fn start(tag: &str) -> DriveSet {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
        let sys = SysDirs::new(".minio.sys").unwrap();
        let ctx = Ctx::background();
        let (mut directories, mut drives, mut endpoints) = (Vec::new(), Vec::new(), Vec::new());
        for drive in 0..DRIVES {
            let directory = std::env::temp_dir().join(format!("s3lite-set-{tag}-{}-{nanos}-{drive}", std::process::id()));
            let ids: Vec<String> = (0..DRIVES).map(|other| format!("\"disk-{other}\"")).collect();
            let format = format!(
                "{{\"version\":\"1\",\"format\":\"xl\",\"id\":\"deployment-1\",\"xl\":{{\"version\":\"3\",\"this\":\"disk-{drive}\",\"sets\":[[{}]],\"distributionAlgo\":\"SIPMOD+PARITY\"}}}}",
                ids.join(",")
            );
            std::fs::create_dir_all(directory.join(".minio.sys")).unwrap();
            std::fs::write(directory.join(".minio.sys").join("format.json"), format).unwrap();
            let endpoint = endpoint_of(&directory, drive);
            endpoints.push(endpoint.clone());
            let storage = new_xl_storage(endpoint, false, Arc::new(DriveHost(DefaultXlStorageHost::new())), sys.clone()).expect("newXLStorage");
            let disk = new_xl_storage_disk_id_check(storage, false);
            disk.set_disk_id(&format!("disk-{drive}"));
            for volume in ["bkt", "other", ".minio.sys/multipart"] {
                let _ = disk.make_vol(&ctx, volume.to_string()).await;
            }
            drives.push(FaultyDrive::over(disk));
            directories.push(directory);
        }
        let handles: Vec<Option<Arc<dyn StorageAPI>>> = drives.iter().map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>)).collect();
        let set = ErasureObjects {
            set_drive_count: DRIVES,
            default_parity_count: 2,
            set_index: 0,
            pool_index: 0,
            get_disks: Arc::new(move || handles.clone()),
            get_lockers: Arc::new(|| (Vec::new(), String::new())),
            get_endpoint_strings: Arc::new({
                let strings: Vec<String> = endpoints.iter().map(Endpoint::string).collect();
                move || strings.clone()
            }),
            get_endpoints: Arc::new(move || endpoints.clone()),
            ns_mutex: new_ns_lock(false),
            deps: ObjectLayerDeps::standalone_with(sys),
        };
        DriveSet { set: Arc::new(set), drives, directories }
    }

    /// Stores an object in the set.
    pub async fn put(&self, bucket: &str, object: &str, data: &[u8]) -> Result<ObjectInfo> {
        self.set.put_object(bucket, object, &mut reader_of(data), ObjectOptions::default()).await
    }

    /// The whole body of an object of the set.
    pub async fn read(&self, bucket: &str, object: &str) -> Result<Vec<u8>> {
        let mut reader = self.set.get_object_n_info(ObjectRef::new(bucket, object), None, &http::HeaderMap::new(), ObjectOptions::default()).await?;
        let body = s3lite_rt::io::read_all(&mut reader).await?;
        let _ = reader.close();
        Ok(body)
    }

    /// The directory of a drive.
    pub fn directory(&self, drive: usize) -> &Path {
        &self.directories[drive]
    }
}
