use super::local_drive_tests::DriveDirectory;
use crate::prelude::Arc;
use crate::{ErasureObjects, FileInfo, ObjectLayerDeps, ObjectOptions, StorageAPI, XlMetaV2};
use crate::{XL_STORAGE_FORMAT_FILE, is_err_read_quorum, new_file_info, new_ns_lock};
use s3lite_time::Timestamp;
use std::sync::Mutex;

const BUCKET: &str = "reports";
const KEY: &str = "report.csv";

impl DriveDirectory {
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
    let drives: Vec<_> = (0..4).map(|_| DriveDirectory::create(BUCKET)).collect();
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
