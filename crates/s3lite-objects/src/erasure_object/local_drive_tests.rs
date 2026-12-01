use crate::StorageAPI;
use crate::prelude::{Arc, SysDirs};
use s3lite_types::cmd::new_endpoint;
use s3lite_xl_storage::cmd::{OsMetrics, new_xl_storage, new_xl_storage_disk_id_check};
use s3lite_xl_storage::host::{DefaultXlStorageHost, TraceBus, XlStorageHost};
use std::path::PathBuf;

struct TestDriveHost(DefaultXlStorageHost);

impl XlStorageHost for TestDriveHost {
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
}

pub(crate) struct DriveDirectory(pub(crate) PathBuf);

impl Drop for DriveDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl DriveDirectory {
    pub(crate) fn create(bucket: &str) -> (Self, Arc<dyn StorageAPI>) {
        Self::create_with_distribution(bucket, "SIPMOD+PARITY")
    }

    pub(crate) fn create_with_distribution(bucket: &str, distribution: &str) -> (Self, Arc<dyn StorageAPI>) {
        let id = uuid::Uuid::new_v4();
        let path = std::env::temp_dir().join(format!("s3lite-unit-drive-{id}"));
        std::fs::create_dir(&path).unwrap();
        let directory = Self(path);
        let sys = SysDirs::standard();
        std::fs::create_dir(directory.0.join(bucket)).unwrap();
        let system = directory.0.join(sys.meta());
        std::fs::create_dir(&system).unwrap();
        let format = format!(
            r#"{{"version":"1","format":"xl","id":"unit-drive-deployment","xl":{{"version":"3","this":"{id}","sets":[["{id}"]],"distributionAlgo":"{distribution}"}}}}"#
        );
        std::fs::write(system.join("format.json"), format).unwrap();
        let mut endpoint = new_endpoint(directory.0.to_str().unwrap()).unwrap();
        endpoint.pool_idx = 0;
        endpoint.set_idx = 0;
        endpoint.disk_idx = 0;
        let host = Arc::new(TestDriveHost(DefaultXlStorageHost::new()));
        let storage = new_xl_storage(endpoint, false, host, sys).unwrap();
        let disk_id = storage.get_disk_id().unwrap();
        let drive = new_xl_storage_disk_id_check(storage, false);
        drive.set_disk_id(&disk_id);
        (directory, drive)
    }
}
