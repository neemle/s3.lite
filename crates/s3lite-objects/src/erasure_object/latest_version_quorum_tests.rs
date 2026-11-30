use crate::prelude::{Arc, SysDirs};
use crate::{ErasureObjects, FileInfo, ObjectLayerDeps, ObjectOptions, StorageAPI, XlMetaV2};
use crate::{XL_STORAGE_FORMAT_FILE, is_err_read_quorum, new_file_info, new_ns_lock};
use s3lite_time::Timestamp;
use s3lite_types::cmd::new_endpoint;
use s3lite_xl_storage::cmd::{OsMetrics, new_xl_storage, new_xl_storage_disk_id_check};
use s3lite_xl_storage::host::{DefaultXlStorageHost, TraceBus, XlStorageHost};
use std::path::PathBuf;
use std::sync::Mutex;

const BUCKET: &str = "reports";
const KEY: &str = "report.csv";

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

struct DriveDirectory(PathBuf);

impl Drop for DriveDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl DriveDirectory {
    fn create() -> (Self, Arc<dyn StorageAPI>) {
        let id = uuid::Uuid::new_v4();
        let path = std::env::temp_dir().join(format!("s3lite-latest-quorum-{id}"));
        std::fs::create_dir(&path).unwrap();
        let directory = Self(path);
        let sys = SysDirs::standard();
        std::fs::create_dir(directory.0.join(BUCKET)).unwrap();
        let system = directory.0.join(sys.meta());
        std::fs::create_dir(&system).unwrap();
        let format = format!(
            r#"{{"version":"1","format":"xl","id":"unit-quorum-deployment","xl":{{"version":"3","this":"{id}","sets":[["{id}"]],"distributionAlgo":"SIPMOD+PARITY"}}}}"#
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

    fn store(&self, mut version: FileInfo, drive_index: usize) {
        version.erasure.index = version.erasure.distribution[drive_index];
        let mut metadata = XlMetaV2::default();
        metadata.add_version(version).unwrap();
        let directory = self.0.join(BUCKET).join(KEY);
        std::fs::create_dir(&directory).unwrap();
        std::fs::write(
            directory.join(XL_STORAGE_FORMAT_FILE),
            metadata.append_to(Vec::new()).unwrap(),
        )
        .unwrap();
    }
}

#[tokio::test]
async fn latest_read_is_retryable_until_a_drive_reconnects_with_the_second_copy() {
    let drives: Vec<_> = (0..4).map(|_| DriveDirectory::create()).collect();
    let mut version = new_file_info(KEY, 2, 2);
    version.volume = BUCKET.into();
    version.version_id = uuid::Uuid::new_v4().to_string();
    version.data_dir = uuid::Uuid::new_v4().to_string();
    version.mod_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
    drives[0].0.store(version.clone(), 0);
    drives[3].0.store(version.clone(), 3);
    let slots = Arc::new(Mutex::new(vec![
        Some(drives[0].1.clone()),
        Some(drives[1].1.clone()),
        Some(drives[2].1.clone()),
        None,
    ]));
    let set = ErasureObjects {
        set_drive_count: 4,
        default_parity_count: 2,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new({
            let slots = slots.clone();
            move || slots.lock().unwrap().clone()
        }),
        get_lockers: Arc::new(|| (Vec::new(), String::new())),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: ObjectLayerDeps::standalone(),
    };
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let unavailable = set.get_object_info(BUCKET, KEY, options.clone()).await.unwrap_err();
    slots.lock().unwrap()[3] = Some(drives[3].1.clone());
    let available = set.get_object_info(BUCKET, KEY, options).await.unwrap();
    assert_eq!(available.version_id, version.version_id);
    assert_eq!(available.mod_time, version.mod_time);
    assert!(is_err_read_quorum(&unavailable), "{unavailable:#}");
}
